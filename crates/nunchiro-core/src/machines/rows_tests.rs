use super::{CLOCKS_EVERY, Held, Line, Sent, What};
use crate::api::Session;
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn session(id: &str, clock: u64, log: &[&str]) -> Session {
    let log: Vec<Value> = log
        .iter()
        .map(|text| {
            json!({"id":text,"sender":"user","at":1,"content":text,"keys":[],"submit":true,"status":"delivered"})
        })
        .collect();
    let mut row: Session = serde_json::from_value(json!({
        "id": id, "kind": "claude", "project": "/demo", "cwd": "/demo", "label": "first", "state": "running",
        "agent_session_id": null, "agent_version": null, "untested": false, "pid": null, "send_log": log
    }))
    .unwrap();
    row.attention.last_activity = clock;
    row
}
fn labelled(mut row: Session, label: &str) -> Session {
    row.label = label.into();
    row
}
fn read(line: &str) -> Line {
    serde_json::from_str(line).unwrap()
}
/// `clean` adds the machine.
fn shown(rows: &[Session]) -> Value {
    let mut rows = serde_json::to_value(rows).unwrap();
    for row in rows.as_array_mut().unwrap() {
        row.as_object_mut().unwrap().remove("machine");
    }
    rows
}

struct Link {
    sent: Sent,
    held: Held,
    now: Instant,
    by_row: bool,
}
impl Link {
    fn new() -> Self {
        Self {
            sent: Sent::default(),
            held: Held::default(),
            now: Instant::now(),
            by_row: true,
        }
    }
    /// Not delivered.
    fn lines(&mut self, rows: &[Session]) -> Vec<String> {
        let next = self
            .sent
            .lines(rows.to_vec(), false, self.by_row, self.now)
            .unwrap();
        let Some((text, sent)) = next else {
            return vec![];
        };
        self.sent = sent;
        text.lines().map(String::from).collect()
    }
    /// One check that arrives whole: the types of its lines.
    fn check(&mut self, rows: &[Session]) -> Vec<String> {
        let lines = self.lines(rows);
        let mut types = vec![];
        for (i, line) in lines.iter().enumerate() {
            let whole = self.held.apply("box", read(line)).unwrap();
            assert_eq!(whole, i + 1 == lines.len(), "{line}");
            let value: Value = serde_json::from_str(line).unwrap();
            types.push(value["type"].as_str().unwrap().to_string());
        }
        types
    }
    fn later(&mut self, by: Duration) {
        self.now += by;
    }
}

#[test]
fn the_receiver_holds_the_same_rows_after_every_kind_of_change() {
    let mut link = Link::new();
    let (a, b, c) = (
        session("a", 1, &["one"]),
        session("b", 1, &[]),
        session("c", 1, &["two"]),
    );
    let grown = session("a", 2, &["one", "more"]);
    let named = labelled(session("b", 5, &[]), "second");
    let steps: [(&str, Vec<Session>, &[&str]); 9] = [
        ("start", vec![a.clone(), b.clone()], &["sessions"]),
        ("nothing", vec![a.clone(), b.clone()], &[]),
        ("a row's state", vec![a, named.clone()], &["row"]),
        ("a row's log", vec![grown.clone(), named.clone()], &["row"]),
        (
            "a new row and a closed one",
            vec![named.clone(), c.clone()],
            &["gone", "row"],
        ),
        (
            "a new row before the others",
            vec![grown.clone(), named.clone(), c.clone()],
            &["row"],
        ),
        (
            "two new rows side by side",
            vec![
                grown.clone(),
                session("d", 1, &[]),
                session("e", 1, &[]),
                named.clone(),
                c.clone(),
            ],
            &["row", "row"],
        ),
        (
            "a new row in the place of a closed one",
            vec![
                grown.clone(),
                session("d", 1, &[]),
                session("f", 1, &[]),
                named.clone(),
                c.clone(),
            ],
            &["gone", "row"],
        ),
        ("another order", vec![c, named, grown], &["sessions"]),
    ];
    for (what, rows, types) in steps {
        assert_eq!(link.check(&rows), types, "{what}");
        assert_eq!(shown(&link.held.rows), shown(&rows), "{what}");
    }
}

#[test]
fn a_log_goes_only_when_it_changed() {
    let mut link = Link::new();
    let row = session("a", 1, &["a long text"]);
    link.check(std::slice::from_ref(&row));
    let lines = link.lines(&[labelled(row, "second")]);
    assert!(!lines[0].contains("a long text"), "{lines:?}");
    assert!(link.held.apply("box", read(&lines[0])).unwrap());
    assert_eq!(link.held.rows[0].send_log[0].content, "a long text");
    // A session that comes back brings its own log.
    link.check(&[]);
    let back = [session("a", 1, &["new text"])];
    link.check(&back);
    assert_eq!(shown(&link.held.rows), shown(&back));
}

#[test]
fn clocks_go_together_every_ten_seconds_and_also_when_none_moved() {
    let mut link = Link::new();
    let rows = |a, b| [session("a", a, &[]), session("b", b, &[])];
    link.check(&rows(1, 1));
    link.later(CLOCKS_EVERY / 2);
    assert!(link.lines(&rows(2, 1)).is_empty());
    let [a, b] = rows(3, 2);
    let changed = [labelled(a, "second"), b];
    assert_eq!(link.check(&changed), ["row"]);
    assert_eq!(link.held.rows[0].attention.last_activity, 3);
    assert_eq!(link.held.rows[1].attention.last_activity, 1);
    link.later(CLOCKS_EVERY / 2);
    let lines = link.lines(&changed);
    assert_eq!(lines.len(), 1, "{lines:?}");
    let line: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(line["at"], json!({"b": 2}));
    assert!(link.held.apply("box", read(&lines[0])).unwrap());
    assert_eq!(shown(&link.held.rows), shown(&changed));
    assert!(link.lines(&changed).is_empty());
    link.later(CLOCKS_EVERY);
    let lines = link.lines(&changed);
    assert_eq!(lines, [r#"{"type":"clocks","at":{},"seq":4}"#]);
}

#[test]
fn a_receiver_that_did_not_ask_gets_full_lists_only() {
    let mut link = Link::new();
    link.by_row = false;
    let row = session("a", 1, &["one"]);
    assert_eq!(link.check(std::slice::from_ref(&row)), ["sessions"]);
    link.later(CLOCKS_EVERY);
    assert!(link.lines(std::slice::from_ref(&row)).is_empty());
    let named = labelled(row, "second");
    assert_eq!(link.check(std::slice::from_ref(&named)), ["sessions"]);
    let moved = labelled(session("a", 2, &["one"]), "second");
    assert!(link.lines(std::slice::from_ref(&moved)).is_empty());
    link.later(CLOCKS_EVERY);
    assert_eq!(link.check(&[moved]), ["sessions"]);
    // The request may be read after the first lists.
    link.by_row = true;
    let third = [labelled(session("a", 2, &["one"]), "third")];
    assert_eq!(link.check(&third), ["row"]);
    assert_eq!(shown(&link.held.rows), shown(&third));
}

#[test]
fn a_new_login_state_sends_the_full_list() {
    let sent = Sent::default();
    let rows = vec![session("a", 1, &[])];
    let now = Instant::now();
    let (_, sent) = sent
        .lines(rows.clone(), false, true, now)
        .unwrap()
        .expect("the first list");
    let (text, _) = sent.lines(rows, true, true, now).unwrap().expect("a list");
    assert!(matches!(
        read(text.trim()).what,
        What::Sessions {
            ssh_login: true,
            ..
        }
    ));
}

#[test]
fn a_lost_repeated_or_early_line_is_a_gap() {
    let list = |seq: Value| json!({"type":"sessions","seq":seq,"sessions":[]});
    let clocks = |seq: u64| json!({"type":"clocks","seq":seq,"at":{}});
    let row = |seq: u64, keep_log: bool| json!({"type":"row","seq":seq,"keep_log":keep_log,"row":session("a", 1, &[])});
    let bare = json!({"type":"sessions","sessions":[]});
    let mut lost_place = row(2, false);
    lost_place["after"] = "b".into();
    let cases = [
        ("a lost line", vec![list(1.into()), clocks(3)]),
        (
            "a repeated line",
            vec![list(1.into()), clocks(2), clocks(2)],
        ),
        (
            "an earlier line",
            vec![list(1.into()), clocks(2), clocks(1)],
        ),
        ("a lost full list", vec![list(1.into()), list(3.into())]),
        (
            "a list without a number",
            vec![list(1.into()), bare.clone()],
        ),
        ("a change before the list", vec![clocks(1)]),
        ("a change after an old list", vec![bare.clone(), clocks(1)]),
        (
            "a change without a number",
            vec![bare.clone(), json!({"type":"gone","id":"a"})],
        ),
        ("a log that is not here", vec![list(1.into()), row(2, true)]),
        ("a place that is not here", vec![list(1.into()), lost_place]),
    ];
    for (what, lines) in cases {
        let mut held = Held::default();
        let (last, before) = lines.split_last().unwrap();
        for line in before {
            held.apply("box", read(&line.to_string())).expect(what);
        }
        assert!(
            held.apply("box", read(&last.to_string())).is_err(),
            "{what}"
        );
    }
    let mut held = Held::default();
    for line in [bare.clone(), bare, list(1.into()), row(2, false), clocks(3)] {
        assert!(
            held.apply("box", read(&line.to_string())).unwrap(),
            "{line}"
        );
    }
}

#[test]
fn a_row_that_the_list_refused_is_no_gap() {
    let mut link = Link::new();
    let (good, bad) = (session("a", 1, &[]), session("../b", 1, &[]));
    link.check(&[good.clone(), bad.clone()]);
    link.later(CLOCKS_EVERY);
    let mut bad = labelled(bad, "second");
    assert_eq!(link.check(&[good.clone(), bad.clone()]), ["row", "clocks"]);
    bad.attention.last_activity = 2;
    link.later(CLOCKS_EVERY);
    assert_eq!(link.check(&[good.clone(), bad]), ["clocks"]);
    assert_eq!(link.check(std::slice::from_ref(&good)), ["gone"]);
    assert_eq!(shown(&link.held.rows), shown(&[good]));
}

#[test]
fn one_new_session_among_many_costs_one_row() {
    let mut link = Link::new();
    let text = "x".repeat(20_000);
    let mut rows: Vec<Session> = (0..67)
        .map(|n| session(&format!("s{n:02}"), 1, &[&text]))
        .collect();
    assert_eq!(link.check(&rows), ["sessions"]);
    rows.insert(33, session("new", 1, &[]));
    let lines = link.lines(&rows);
    let bytes: usize = lines.iter().map(|l| l.len() + 1).sum();
    println!("{bytes} bytes for one new session");
    assert!(bytes < 4_000, "{bytes} bytes");
    assert!(link.held.apply("box", read(&lines[0])).unwrap());
    assert_eq!(shown(&link.held.rows), shown(&rows));
}

#[test]
fn a_new_row_behind_a_refused_one_names_the_last_good_one() {
    let mut link = Link::new();
    let (good, bad) = (session("a", 1, &[]), session("../b", 1, &[]));
    let end = session("d", 1, &[]);
    link.check(&[good.clone(), bad.clone(), end.clone()]);
    let new = session("c", 1, &[]);
    let rows = [good.clone(), bad.clone(), new.clone(), end.clone()];
    assert_eq!(link.check(&rows), ["row"]);
    assert_eq!(shown(&link.held.rows), shown(&[good, new, end.clone()]));
    // Nothing good before it: it is the first.
    let mut link = Link::new();
    link.check(&[bad.clone(), end.clone()]);
    let first = session("a", 1, &[]);
    assert_eq!(link.check(&[bad, first.clone(), end.clone()]), ["row"]);
    assert_eq!(shown(&link.held.rows), shown(&[first, end]));
}
