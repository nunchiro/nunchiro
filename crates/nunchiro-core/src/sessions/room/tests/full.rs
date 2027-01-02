//! A room log at its limits. What it costs is in `limit.rs`.
use super::*;
use crate::room::{Asked, LOG_MAX_BYTES, LOG_MAX_MESSAGES, faults};

struct Room {
    log: Log,
    home: PathBuf,
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}
/// A room of `lines` messages from `a` to `b`, written straight into its file; `tail` ends the last one.
fn room(name: &str, lines: usize, tail: &str) -> Room {
    let home = std::env::temp_dir().join(format!("ns-full-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let log = Log::open(&home, Path::new(&format!("/{name}")));
    fs::create_dir_all(log.dir()).unwrap();
    let mut text = String::new();
    for n in 1..=lines {
        text.push_str(&format!(
            r#"{{"id":"m{n}","kind":"message","from":"a","to":"b","thread":"m{n}","body":"b","created_by":"agent","ts":{n}}}"#
        ));
        text.push_str(if n == lines { tail } else { "\n" });
    }
    fs::write(log.dir().join("log.jsonl"), text).unwrap();
    Room { log, home }
}
fn draft(from: &str, body: &str, by: By) -> Draft {
    Draft {
        kind: Kind::Message,
        from: from.into(),
        to: "lead".into(),
        thread: None,
        reply_to: None,
        body: body.into(),
        created_by: by,
        peers: true,
    }
}

#[test]
fn a_room_takes_line_10_001() {
    let room = room("line-10001", 10_000, "\n");
    let taken = room.log.add(draft("w1", "one more", By::Agent)).unwrap();
    assert_eq!(taken.id, "m10001");
}
/// Every agent is refused, the person is told once and can still write.
fn refuses(room: &Room) {
    for from in ["w1", "w2"] {
        assert_eq!(
            room.log.add(draft(from, "one", By::Agent)).unwrap_err(),
            "room_full: this project's room log is at its limit (50000 messages or 64 MB); the person was told"
        );
    }
    let told = room.log.find(|m| m.kind == Kind::Cap).unwrap();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].to, PERSON);
    // An ask's timeout still lands, so a timed-out wait can report it.
    let timeout = Draft {
        kind: Kind::Timeout,
        ..draft("w1", "t", By::Agent)
    };
    room.log.event(timeout).unwrap();
    room.log
        .add(draft(PERSON, "I move it aside", By::Person))
        .unwrap();
}
#[test]
fn a_room_full_of_lines_refuses_agents_and_tells_the_person_once() {
    refuses(&room("lines", LOG_MAX_MESSAGES, "\n"));
}
#[test]
fn a_room_full_of_bytes_refuses_agents_and_tells_the_person_once() {
    // Few messages, and lines that do not parse: they count as bytes only.
    let line = "x".repeat(1023) + "\n";
    let long = "\n".to_string() + &line.repeat(LOG_MAX_BYTES as usize / line.len());
    refuses(&room("bytes", 1, &long));
}
/// The lines about the size that the person got.
fn warned(room: &Room) -> Vec<Message> {
    room.log.find(|m| m.thread == "room-full").unwrap()
}
/// While there is still room, the person reads once at each step how full the record is and what to do.
#[test]
fn the_person_is_told_at_half_and_at_80_percent_once() {
    // The lines before the step: at 80 % the first message also brings the line of the half that nobody told.
    for (percent, start, before) in [(50, 24_998, 0), (80, 39_997, 1)] {
        let room = room(&format!("step-{percent}"), start, "\n");
        let send = |body: &str| room.log.add(draft("w1", body, By::Agent)).unwrap();
        send("below the step");
        assert_eq!(warned(&room).len(), before, "{percent}");
        // A line that the core writes counts as well.
        (room.log)
            .typed("lead", "w1", "the step".into(), By::Agent, None)
            .unwrap();
        send("after it");
        send("and one more");
        let told = warned(&room);
        assert_eq!(told.len(), before + 1, "{percent}: {told:?}");
        let last = told.last().unwrap();
        let folder = room.log.dir().display().to_string();
        let percent = format!("{percent} %");
        for part in [&percent, "50000 messages or 64 MB", "log.jsonl", &folder] {
            assert!(last.body.contains(part), "{part}: {}", last.body);
        }
        assert_eq!((last.to.as_str(), last.created_by), (PERSON, By::Core));
    }
}
/// The line is no message of an agent: it takes no place in the person's inbox. Its step is what it is known by, so a
/// project folder that moves brings it no second time.
#[test]
fn the_line_about_the_size_fills_no_inbox_and_stays_one_after_a_move() {
    let room = room("no-place", 24_949, "\n");
    let to_person = |n: usize| Draft {
        to: PERSON.into(),
        ..draft(&format!("w{n}"), "a report", By::Agent)
    };
    for n in 1..=50 {
        room.log.add(to_person(n)).unwrap();
    }
    assert_eq!(room.log.unread(PERSON).unwrap(), 50);
    assert!(warned(&room).is_empty());
    let full = room.log.add(to_person(51)).unwrap_err();
    assert!(full.starts_with("inbox_full"), "{full}");

    let room = room_of("one-place-left");
    for n in 1..=49 {
        room.log.add(to_person(n)).unwrap();
    }
    assert_eq!(warned(&room).len(), 1);
    room.log.add(to_person(50)).unwrap();
    let moved = Path::new("/moved-with-its-room");
    let to = Log::open(&room.home, moved);
    fs::rename(room.log.dir(), to.dir()).unwrap();
    to.typed("lead", "w1", "after the move".into(), By::Agent, None)
        .unwrap();
    assert_eq!(to.find(|m| m.thread == "room-full").unwrap().len(), 1);
}
/// A record that reaches the half with the next message.
fn room_of(name: &str) -> Room {
    room(name, 24_999, "\n")
}
/// An agent can name its own thread like that: the timeout of its ask is a line like any other.
#[test]
fn a_timeout_in_a_thread_of_that_name_fills_the_inbox() {
    let room = room("timeout-counts", 1, "\n");
    let to_person = |n: usize| Draft {
        to: PERSON.into(),
        ..draft(&format!("w{n}"), "a report", By::Agent)
    };
    for n in 1..=49 {
        room.log.add(to_person(n)).unwrap();
    }
    let timeout = Draft {
        kind: Kind::Timeout,
        thread: Some("room-full".into()),
        created_by: By::Core,
        ..to_person(50)
    };
    room.log.event(timeout).unwrap();
    let full = room.log.add(to_person(51)).unwrap_err();
    assert!(full.starts_with("inbox_full"), "{full}");
}
#[test]
fn a_question_that_reaches_the_step_shows_the_line_at_once() {
    let room = room_of("question-step");
    let project = PathBuf::from("/question-step");
    let mine = |e: &crate::events::Event| e.project == project;
    let (_, start, _) = crate::events::read(None, mine);
    let line = Draft {
        thread: Some("lf-1".into()),
        kind: Kind::Ask,
        ..draft("w1", "which?", By::Core)
    };
    let asked = Asked {
        task: None,
        title: "t".into(),
        place: "/p".into(),
        text: "which?".into(),
        options: vec![],
        delivery: 1,
    };
    (room.log)
        .question(line, QuestionNote::Asked(asked))
        .unwrap();
    assert_eq!(warned(&room).len(), 1);
    let (events, _, _) = crate::events::read(Some(start), mine);
    assert_eq!(events.len(), 1, "the caller shows the question itself");
}
/// The policy writes a team line without the lock of the sessions, so two writers can reach the step at once.
#[test]
fn writers_at_once_tell_the_person_one_time() {
    for round in 0..10 {
        let room = room(&format!("at-once-{round}"), 24_998, "\n");
        let (home, start) = (&room.home, std::sync::Barrier::new(4));
        let project = format!("/at-once-{round}");
        std::thread::scope(|scope| {
            for n in 0..4 {
                let (start, project) = (&start, Path::new(&project));
                scope.spawn(move || {
                    let log = Log::open(home, project);
                    start.wait();
                    let by = By::Agent;
                    log.typed("lead", &format!("w{n}"), "x".into(), by, None)
                });
            }
        });
        let told = warned(&room);
        assert_eq!(told.len(), 1, "round {round}: {told:?}");
        let all = room.log.read().unwrap();
        assert_eq!(all.len(), 25_003);
        assert!(
            all.iter()
                .enumerate()
                .all(|(at, m)| m.id == format!("m{}", at + 1))
        );
    }
}
#[test]
fn a_record_that_is_half_full_of_bytes_tells_the_person_too() {
    let line = "x".repeat(1023) + "\n";
    let long = "\n".to_string() + &line.repeat(LOG_MAX_BYTES as usize / 2 / line.len());
    let room = room("half-bytes", 1, &long);
    room.log.add(draft("w1", "one", By::Agent)).unwrap();
    let told = warned(&room);
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].body.contains("50 %"), "{told:?}");
}
#[test]
fn a_window_without_pins_reads_no_log_for_them() {
    let room = room("no-pins", 3, "\n");
    faults::READS.set(0);
    assert!(room.log.pins().unwrap().is_empty());
    assert_eq!(faults::READS.get(), 0, "nothing is pinned");
    room.log.pin("m2", true).unwrap();
    assert_eq!(room.log.pins().unwrap(), ["m2"]);
    room.log.pin("m2", false).unwrap();
    faults::READS.set(0);
    assert!(room.log.pins().unwrap().is_empty());
    assert_eq!(faults::READS.get(), 0, "nothing is pinned any more");
}
#[test]
fn a_look_for_an_open_ask_is_no_pass_per_answered_ask() {
    let (mut f, lead, worker, _) = Fix::room("full-asks");
    let log = Log::open(&f.home, &f.home.join("p"));
    for n in 0..5 {
        let ask = ask_to(&mut f, &worker, &lead, &format!("q{n}"));
        let reply = Draft {
            kind: Kind::Reply,
            to: worker.clone(),
            reply_to: Some(ask.id),
            ..draft(&lead, &format!("a{n}"), By::Agent)
        };
        log.add(reply).unwrap();
    }
    OPEN_ASK_CALLS.set(0);
    assert!(!f.core.asks_lead(&worker, &lead));
    assert_eq!(OPEN_ASK_CALLS.get(), 0, "passes over the log");
    ask_to(&mut f, &worker, &lead, "the open one");
    OPEN_ASK_CALLS.set(0);
    assert!(f.core.asks_lead(&worker, &lead));
    assert_eq!(OPEN_ASK_CALLS.get(), 1, "passes over the log");
}
#[test]
fn an_ask_to_the_person_is_open_until_the_person_writes_in_its_thread() {
    let room = room("person-ask", 1, "\n");
    let ask = |body| {
        let to_person = Draft {
            kind: Kind::Ask,
            to: PERSON.into(),
            ..draft("w1", body, By::Agent)
        };
        room.log.add(to_person).unwrap()
    };
    let (first, second) = (ask("one?"), ask("two?"));
    let open = || {
        let ids = |all: &[Message]| -> Vec<String> {
            let open = open_asks(all, |_| true);
            open.into_iter().map(|m| m.id.clone()).collect()
        };
        room.log.scan(ids).unwrap()
    };
    let answer = |from: &str, by| {
        let thread = Some(first.thread.clone());
        room.log
            .add(Draft {
                thread,
                ..draft(from, "an answer", by)
            })
            .unwrap()
    };
    answer("w2", By::Agent);
    assert_eq!(open(), [first.id.clone(), second.id.clone()]);
    answer(PERSON, By::Person);
    assert_eq!(open(), [second.id]);
}
#[test]
fn only_the_last_line_that_asks_a_question_is_unread() {
    let room = room("taken-back", 1, "\n");
    let asked = |delivery| Asked {
        task: None,
        title: "t".into(),
        place: "/p".into(),
        text: "which?".into(),
        options: vec![],
        delivery,
    };
    let ask = |thread: &str, body, delivery| {
        let line = Draft {
            kind: Kind::Ask,
            thread: Some(thread.into()),
            ..draft("w1", body, By::Agent)
        };
        room.log.ask_first(line, asked(delivery)).unwrap().id
    };
    ask("lf-1", "asked", 1);
    let again = ask("lf-1", "asked again", 2);
    ask("lf-2", "withdrawn", 1);
    let end = Draft {
        kind: Kind::Reply,
        to: PERSON.into(),
        thread: Some("lf-2".into()),
        ..draft("lead", "gone", By::Core)
    };
    room.log.question(end, QuestionNote::Withdrawn).unwrap();
    let plain = room.log.add(draft("w2", "plain", By::Agent)).unwrap().id;
    let inbox = room.log.inbox("lead").unwrap();
    let ids: Vec<_> = inbox.into_iter().map(|m| m.id).collect();
    assert_eq!(ids, [again, plain]);
    assert_eq!(room.log.unread("lead").unwrap(), 2);
}
#[test]
fn one_check_takes_2_mb_at_most_and_the_next_goes_on_after_it() {
    const LINES: usize = 25_000;
    let room = room("parts", LINES, "\n");
    let (mut read, mut waiting) = (vec![], 1);
    while waiting > 0 {
        let (part, left) = room.log.check("b").unwrap();
        let bytes: usize = part
            .iter()
            .map(|m| serde_json::to_vec(m).unwrap().len())
            .sum();
        assert!(bytes <= 2 << 20, "{bytes} bytes in one part");
        read.extend(part.into_iter().map(|m| m.id));
        assert_eq!(left, LINES - read.len());
        waiting = left;
    }
    let want: Vec<_> = (1..=LINES).map(|n| format!("m{n}")).collect();
    assert!(read == want, "each once, in order");
}
#[test]
fn a_long_read_keeps_the_newest_read_times() {
    let room = room("read-times", 2_500, "\n");
    room.log.reached(&["old".into()]).unwrap();
    std::thread::sleep(Duration::from_millis(2));
    assert_eq!(room.log.check("b").unwrap().0.len(), 2_500);
    let saved = fs::read(room.log.dir().join("cursors.json")).unwrap();
    let saved: Value = serde_json::from_slice(&saved).unwrap();
    let got = saved["got"].as_object().unwrap();
    assert_eq!(got.len(), 2_000);
    assert!(!got.contains_key("old"), "the oldest goes first");
}

/// One log line as the core stores it.
fn stored(id: &str, kind: &str, from: &str, to: &str, thread: &str, more: Value) -> String {
    let mut line = json!({"id": id, "kind": kind, "from": from, "to": to, "thread": thread,
        "body": "b", "created_by": "agent", "ts": 1});
    let more = more.as_object().unwrap().clone();
    line.as_object_mut().unwrap().extend(more);
    line.to_string() + "\n"
}
fn parsed(lines: &str) -> Vec<Message> {
    let lines = lines.lines();
    lines.map(|l| serde_json::from_str(l).unwrap()).collect()
}
#[test]
fn a_long_thread_gives_its_newest_part_and_says_how_many_are_left_out() {
    let (mut f, _, worker, _) = Fix::room("long-thread");
    let log = Log::open(&f.home, &f.home.join("p"));
    fs::create_dir_all(log.dir()).unwrap();
    // Escapes count: each of these bodies is 16 KB in the reply.
    let body = json!({"body": "\n".repeat(8192)});
    let line = |n: usize, thread: &str, more: &Value| {
        stored(&format!("m{n}"), "message", "a", "b", thread, more.clone())
    };
    let mut lines: String = (1..=200).map(|n| line(n, "long", &body)).collect();
    lines += &line(201, "short", &body);
    lines += &line(202, "one", &body);
    lines += &line(203, "one", &json!({"body": "x".repeat(3 << 20)}));
    fs::write(log.dir().join("log.jsonl"), lines).unwrap();
    let mut read = |thread: &str| {
        let caller = f.caller(&worker);
        let request = Request::RoomThread {
            thread: thread.into(),
            project: None,
        };
        let reply = f.core.handle_agent(&caller, request).unwrap();
        let bytes = serde_json::to_vec(&reply).unwrap().len();
        let Reply::Room { messages, more, .. } = reply else {
            panic!("not a room reply");
        };
        let ids: Vec<_> = messages.into_iter().map(|l| l.message.id).collect();
        (ids, more, bytes)
    };
    let (ids, more, bytes) = read("long");
    assert!(bytes < (2 << 20) + 1024, "{bytes} bytes in the reply");
    let left = 200 - ids.len();
    let newest: Vec<_> = (left + 1..=200).map(|n| format!("m{n}")).collect();
    assert_eq!(ids, newest, "the newest, in order");
    let said = format!("{left} older messages are left out: only the newest are shown");
    assert_eq!(more, Some(said));
    assert_eq!(read("short").1, None, "all of it is shown");
    let (ids, more, _) = read("one");
    assert_eq!(ids, ["m203"], "a message over the size comes alone");
    let said = "1 older message is left out: only the newest are shown";
    assert_eq!(more.as_deref(), Some(said));
}
#[test]
fn a_page_of_the_window_stays_below_what_another_mac_can_read() {
    let room = room("page", 1, "\n");
    let body = json!({"body": "\n".repeat(8192)});
    let line = |n| stored(&format!("m{n}"), "message", "a", "b", "t", body.clone());
    let lines: String = (1..=600).map(line).collect();
    fs::write(room.log.dir().join("log.jsonl"), lines).unwrap();
    let (page, reset, id) = room.log.page(None, 500).unwrap();
    let bytes = serde_json::to_vec(&page).unwrap().len();
    assert!(bytes < 7 << 20, "{bytes} bytes in one page");
    assert!(reset && page.last().unwrap().id == "m600");
    // A later read that finds too much starts over with the newest; one that fits does not.
    let (again, reset, _) = room.log.page(Some((150, id)), 500).unwrap();
    assert_eq!((again.len(), reset), (page.len(), true));
    let (some, reset, _) = room.log.page(Some((590, id)), 500).unwrap();
    assert_eq!((some.len(), reset), (10, false));
}
#[test]
fn a_damaged_line_hides_no_open_ask() {
    let ask = stored("m7", "ask", "worker", "lead", "t", json!({}));
    for id in ["bad", "m3"] {
        let after = stored(id, "message", "lead", "worker", "t", json!({}));
        let all = parsed(&(ask.clone() + &after));
        let open = open_asks(&all, |_| true);
        assert_eq!(open.len(), 1, "a line {id} is no answer");
    }
    let after = stored("m8", "message", "lead", "worker", "t", json!({}));
    assert!(open_asks(&parsed(&(ask + &after)), |_| true).is_empty());
}
#[test]
fn an_ask_to_the_person_with_a_doubled_id_never_times_out() {
    let mine = stored("m2", "ask", "w1", PERSON, "a", json!({}));
    let other = stored("m2", "ask", "w2", "lead", "b", json!({}));
    for all in [mine.clone() + &other, other + &mine] {
        let late = late_asks(&parsed(&all), ASK_TTL_MS + 1, ASK_TTL_MS);
        let to: Vec<_> = late.iter().map(|m| m.to.as_str()).collect();
        assert_eq!(to, ["lead"]);
    }
}
#[test]
fn a_notice_from_an_older_limit_hides_no_new_one() {
    let room = room("old-notice", LOG_MAX_MESSAGES, "\n");
    let path = room.log.dir().join("log.jsonl");
    let old = json!({"body": "the room log is full; agents can send nothing more until it is moved aside"});
    let old = stored("m1", "cap", "a", PERSON, "room-full", old);
    let text = fs::read_to_string(&path).unwrap();
    let rest = text.split_once('\n').unwrap().1;
    fs::write(&path, old + rest).unwrap();
    for from in ["w1", "w2"] {
        room.log.add(draft(from, "one", By::Agent)).unwrap_err();
    }
    let told = room.log.find(|m| m.kind == Kind::Cap).unwrap();
    assert_eq!(told.len(), 2, "the old one and one for this limit");
}
/// A file of the room that cannot be read is an error, and no change writes over it. The messages still show.
#[test]
fn an_unreadable_room_file_is_kept_and_named() {
    type Act = fn(&Log) -> Result<(), String>;
    let table: [(&str, Act); 4] = [
        ("cursors.json", |log| log.check("lead").map(drop)),
        ("cursors.json", |log| log.reached(&["s1".into()])),
        ("pins.json", |log| log.pin("m2", true).map(drop)),
        ("names.json", |log| log.name_seat("gone", "Inbox")),
    ];
    let mut f = Fix::new("unread-files");
    let project = f.home.join("p");
    fs::create_dir_all(&project).unwrap();
    let log = Log::open(&f.home, &project);
    for body in ["one", "two", "three"] {
        log.add(draft(PERSON, body, By::Person)).unwrap();
    }
    for (name, change) in &table {
        let file = log.dir().join(name);
        change(&log).unwrap();
        let good = fs::read(&file).unwrap();
        // Also a whole state with something after it: the next change would drop that.
        for bad in [[&good[..], b"{}"].concat(), b"{ not json".to_vec()] {
            fs::write(&file, &bad).unwrap();
            let why = change(&log).unwrap_err();
            assert!(why.contains(name), "{why}");
            assert_eq!(fs::read(&file).unwrap(), bad);
        }
        let read = Request::RoomRead {
            project: Some(project.clone()),
            since: None,
            log: None,
        };
        let Ok(Reply::RoomRead { messages, .. }) = f.core.handle(read) else {
            panic!("{name}: no messages")
        };
        assert_eq!(messages.len(), 3, "{name}");
        let marked = || crate::store::unread::list(&f.home);
        assert!(marked()[0].file.ends_with(name), "{:?}", marked());
        fs::write(&file, good).unwrap();
        change(&log).unwrap();
        assert_eq!(marked(), []);
    }
    // A log whose identity is not known is no new log: the read positions stay.
    let cursors = log.dir().join("cursors.json");
    let good = fs::read(&cursors).unwrap();
    for (name, change) in &table[..2] {
        for reads in 0..20 {
            let file = log.dir().join("log.jsonl");
            crate::store::FAIL_READ.set(Some((file, reads, 2)));
            let done = change(&log);
            if !crate::store::read_failed() {
                break;
            }
            assert!(done.is_err(), "{name}, read {reads}");
            assert_eq!(fs::read(&cursors).unwrap(), good, "{name}, read {reads}");
        }
    }
    // A line that cannot be read is counted; the others show.
    let mut all = fs::read_to_string(log.dir().join("log.jsonl")).unwrap();
    all.push_str("not json\n");
    fs::write(log.dir().join("log.jsonl"), all).unwrap();
    assert_eq!(log.read().unwrap().len(), 3);
    let marks = || crate::store::unread::list(&f.home);
    assert_eq!(marks()[0].lines, Some(1));
    // Another read of the same log is no news for the window, and a change of the read positions reads no line.
    let moved = crate::store::unread::moved();
    log.read().unwrap();
    log.reached(&["s1".into()]).unwrap();
    assert_eq!(marks()[0].lines, Some(1));
    assert_eq!(crate::store::unread::moved(), moved);
    // The mark goes when the line is repaired in the same file, and when the user moves a bad log away.
    let file = log.dir().join("log.jsonl");
    let bad = fs::read_to_string(&file).unwrap();
    let line = bad.lines().next().unwrap().replace("\"m1\"", "\"m4\"");
    fs::write(&file, bad.replace("not json", &line)).unwrap();
    assert_eq!(log.read().unwrap().len(), 4);
    assert_eq!(crate::store::unread::list(&f.home), []);
    fs::write(&file, &bad).unwrap();
    log.read().unwrap();
    fs::remove_file(&file).unwrap();
    assert_eq!(log.read().unwrap().len(), 0);
    assert_eq!(crate::store::unread::list(&f.home), []);
}

/// A torn line that gets its missing end in place starts with the same bytes as before.
#[test]
fn a_torn_line_that_is_completed_in_place_leaves_no_mark() {
    let f = Fix::new("torn-line");
    let project = f.home.join("p");
    fs::create_dir_all(&project).unwrap();
    let log = Log::open(&f.home, &project);
    log.add(draft(PERSON, "one", By::Person)).unwrap();
    let file = log.dir().join("log.jsonl");
    let good = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{}\n", &good[..good.len() / 2])).unwrap();
    assert_eq!(log.read().unwrap().len(), 0);
    assert_eq!(crate::store::unread::list(&f.home)[0].lines, Some(1));
    fs::write(&file, &good).unwrap();
    assert_eq!(log.read().unwrap().len(), 1);
    assert_eq!(crate::store::unread::list(&f.home), []);
}
