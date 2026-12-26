use super::super::*;
use super::{Files, Kept, ROOM, Stamp, drop_unused};
use std::{io::Write, sync::mpsc, time::Duration};

/// 2026-10-28 12:00:00 UTC.
const NOW: i64 = 1_793_188_800;
fn utc(_: i64) -> i64 {
    0
}

struct Codex {
    home: PathBuf,
}
impl Codex {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("ns-kept-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("codex/sessions/2026")).unwrap();
        Self {
            home: fs::canonicalize(dir).unwrap(),
        }
    }
    fn path(&self, name: &str) -> PathBuf {
        self.home.join("codex/sessions/2026").join(name)
    }
    fn write(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }
    fn append(&self, name: &str, text: &str) {
        let mut f = fs::OpenOptions::new()
            .append(true)
            .open(self.path(name))
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }
    fn row(&self, limits_only: bool, now: i64, mut budget: Budget) -> Row {
        budget.limits_only = limits_only;
        self.row_in(&utc, now, budget)
    }
    fn row_in(&self, offset: &dyn Fn(i64) -> i64, now: i64, mut budget: Budget) -> Row {
        let own = |a: Agent| (a == Agent::Codex).then(|| self.home.join("codex"));
        let rows = rows(&self.home, &own, now, offset, &mut budget).unwrap();
        rows.into_iter().find(|r| r.agent == Agent::Codex).unwrap()
    }
    /// One look of a staffing choice: its row, held to the full read of the same files, and the bytes it read.
    fn look(&self, now: i64) -> (Row, u64) {
        let before = BYTES_READ.get();
        let row = self.row(true, now, Budget::request());
        let read = BYTES_READ.get() - before;
        assert_eq!(row, self.row(false, now, Budget::request()));
        (row, read)
    }
}
impl Drop for Codex {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn model(name: &str) -> String {
    let line = serde_json::json!({"timestamp": "2026-10-28T11:00:00Z", "type": "turn_context",
        "payload": {"model": name}});
    format!("{line}\n")
}
/// A turn that brings the session's total to `total` (its time, too: a larger total is later) with `input` new tokens,
/// and a 5 h window `used` percent full that resets `reset` seconds after `NOW`.
fn turn(total: u64, input: u64, used: u64, reset: i64) -> String {
    let at = format!("2026-10-28T11:{:02}:{:02}Z", total / 60 % 60, total % 60);
    let line = serde_json::json!({"timestamp": at, "type": "event_msg", "payload": {
        "type": "token_count",
        "info": {"total_token_usage": {"total_tokens": total},
            "last_token_usage": {"input_tokens": input, "output_tokens": 0}},
        "rate_limits": {
            "primary": {"used_percent": used, "window_minutes": 300, "resets_at": NOW + reset},
            "secondary": {"used_percent": 10, "window_minutes": 10080, "resets_at": NOW + 5 * DAY}}}});
    format!("{line}\n")
}
fn left(row: &Row) -> Option<u8> {
    row.session.map(|l| l.left_pct)
}

#[test]
fn a_second_look_reads_only_what_is_new() {
    let c = Codex::new("new-only");
    let first = model("gpt-5") + &turn(100, 100, 20, 3600);
    c.write("a.jsonl", &first);
    c.write("b.jsonl", &turn(7, 7, 10, 3600));
    let all = (first.len() + turn(7, 7, 10, 3600).len()) as u64;
    assert_eq!(c.look(NOW).1, all, "the first look reads every file");
    let (row, read) = c.look(NOW);
    assert_eq!((row.today, read), (107, 0), "nothing changed, nothing read");
    // The new turn has no model line of its own, and repeats no total: both come from the lines read before.
    let more = turn(100, 100, 30, 3600) + &turn(150, 50, 40, 3600);
    c.append("a.jsonl", &more);
    let (row, read) = c.look(NOW);
    assert_eq!((row.today, left(&row)), (157, Some(60)));
    assert_eq!(read, more.len() as u64, "only the new lines are read");
    assert_eq!(row.last_24h.unpriced, 7, "the new turn keeps its model");
}

#[test]
fn an_unfinished_last_line_is_read_again_with_its_rest() {
    let c = Codex::new("half");
    let (one, two) = (turn(100, 100, 20, 3600), turn(150, 50, 40, 3600));
    let (head, rest) = two.split_at(two.len() / 2);
    c.write("a.jsonl", &(one.clone() + head));
    assert_eq!(c.look(NOW).0.today, 100);
    assert_eq!(c.look(NOW).1, 0);
    // The whole record without its newline counts already, and its newline does not count it twice.
    c.append("a.jsonl", rest.trim_end());
    let (row, read) = c.look(NOW);
    assert_eq!((row.today, read), (150, two.len() as u64 - 1));
    c.append("a.jsonl", "\n");
    assert_eq!(c.look(NOW).0.today, 150);
    // An unfinished model line does not price the turn that ends up in the same line's place.
    c.append("a.jsonl", model("gpt-5").trim_end());
    c.look(NOW);
    c.append("a.jsonl", &("\n".to_string() + &turn(160, 10, 40, 3600)));
    assert_eq!(c.look(NOW).0.last_24h.unpriced, 150);
}

#[test]
fn a_line_over_the_cap_is_skipped_also_while_it_grows() {
    let c = Codex::new("long");
    let long = "x".repeat(MAX_LINE + 10);
    c.write("a.jsonl", &(turn(100, 100, 20, 3600) + &long));
    assert_eq!(c.look(NOW).0.today, 100);
    c.append("a.jsonl", &(long + "\n" + &turn(150, 50, 40, 3600)));
    assert_eq!(c.look(NOW).0.today, 150);
    let more = turn(160, 10, 40, 3600);
    c.append("a.jsonl", &more);
    let (row, read) = c.look(NOW);
    assert_eq!((row.today, read), (160, more.len() as u64));
}

#[test]
fn a_file_that_shrank_or_was_replaced_is_read_again() {
    let c = Codex::new("replaced");
    c.write(
        "a.jsonl",
        &(turn(100, 100, 20, 3600) + &turn(150, 50, 40, 3600)),
    );
    assert_eq!(c.look(NOW).0.today, 150);
    c.write("a.jsonl", &turn(30, 30, 20, 3600));
    assert_eq!(c.look(NOW).0.today, 30, "shrank");
    c.write("a.jsonl", &turn(40, 40, 20, 3600));
    assert_eq!(c.look(NOW).0.today, 40, "same size");
    c.write(
        "a.jsonl",
        &(turn(50, 50, 20, 3600) + &turn(70, 20, 20, 3600)),
    );
    assert_eq!(c.look(NOW).0.today, 70, "written over, longer");
    // Another file under the same name, which starts with the same bytes.
    let longer = turn(50, 50, 20, 3600) + &turn(70, 20, 20, 3600) + &turn(75, 5, 20, 3600);
    fs::write(c.home.join("next"), &longer).unwrap();
    fs::rename(c.home.join("next"), c.path("a.jsonl")).unwrap();
    let (row, read) = c.look(NOW);
    assert_eq!((row.today, read), (75, longer.len() as u64), "replaced");
}

#[test]
fn removed_and_old_files_and_passed_resets_leave_the_row() {
    let c = Codex::new("gone");
    c.write("a.jsonl", &turn(100, 100, 20, 3600));
    c.write("b.jsonl", &turn(107, 7, 50, 60));
    let (row, _) = c.look(NOW);
    assert_eq!((row.today, left(&row)), (107, Some(50)));
    // The clock moves, the files do not: a passed reset is judged again without a read.
    let (row, read) = c.look(NOW + 120);
    assert_eq!((left(&row), read), (Some(80), 0));
    assert_eq!(c.look(NOW + DAY).0.today, 0, "yesterday's tokens");
    fs::remove_file(c.path("b.jsonl")).unwrap();
    assert_eq!(c.look(NOW).0.today, 100, "removed");
    let old = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs((NOW - 9 * DAY - 1) as u64);
    let f = fs::OpenOptions::new().write(true).open(c.path("a.jsonl"));
    f.unwrap().set_modified(old).unwrap();
    let (row, read) = c.look(NOW);
    assert_eq!((row.today, row.session, read), (0, None, 0), "past 9 days");
}

#[test]
fn the_budget_counts_kept_files_as_a_full_read_does() {
    let c = Codex::new("budget");
    c.write("a.jsonl", &turn(100, 100, 20, 3600));
    c.write("b.jsonl", &turn(100, 100, 20, 3600));
    c.look(NOW);
    let one_file = || Budget::new(100, 1, u64::MAX);
    let row = c.row(true, NOW, one_file());
    assert_eq!((row.today, row.partial), (100, true));
    assert_eq!(row, c.row(false, NOW, one_file()));
}

#[test]
fn a_file_with_more_records_than_the_room_is_counted_and_not_kept() {
    let c = Codex::new("room");
    let turns = ROOM / 128;
    let text: String = (1..=turns as u64).map(|i| turn(i, 1, 20, 3600)).collect();
    c.write("a.jsonl", &text);
    for _ in 0..2 {
        let (row, read) = c.look(NOW);
        assert_eq!((row.today, read), (turns as u64, text.len() as u64));
    }
}

#[test]
fn looks_at_the_same_moment_agree_with_a_full_read() {
    let c = Codex::new("same-moment");
    c.write("a.jsonl", &model("gpt-5"));
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                let mut last = 0;
                while !done.load(std::sync::atomic::Ordering::SeqCst) {
                    let today = c.row(true, NOW, Budget::request()).today;
                    assert!(
                        today >= last,
                        "an older state came back: {today} after {last}"
                    );
                    last = today;
                }
            });
        }
        for i in 1..=200 {
            let line = turn(i, 1, 20, 3600);
            let (head, rest) = line.split_at(line.len() / 3);
            c.append("a.jsonl", head);
            c.append("a.jsonl", rest);
        }
        done.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    assert_eq!(c.look(NOW).0.today, 200);
}

#[test]
fn a_read_that_stands_still_stops_no_other_read() {
    let (slow, other) = (Codex::new("slow"), Codex::new("other"));
    slow.write("a.jsonl", &turn(100, 100, 20, 3600));
    slow.look(NOW);
    slow.append("a.jsonl", &turn(150, 50, 40, 3600));
    other.write("a.jsonl", &turn(7, 7, 10, 3600));
    let (entered, in_file) = mpsc::channel();
    let (open, gate) = mpsc::channel::<()>();
    let (finished, others) = mpsc::channel();
    std::thread::scope(|s| {
        let slow = &slow;
        let standing = s.spawn(move || {
            // The zone is asked for each turn as its line is read: at the new turn, the read stands still in the file.
            let new_turn = epoch("2026-10-28T11:02:30Z").unwrap();
            let zone = move |t: i64| {
                if t == new_turn {
                    entered.send(()).unwrap();
                    let _ = gate.recv();
                }
                0
            };
            let mut budget = Budget::request();
            budget.limits_only = true;
            slow.row_in(&zone, NOW, budget).today
        });
        in_file.recv().unwrap();
        slow.append("a.jsonl", &turn(160, 10, 40, 3600));
        s.spawn(|| {
            let of_other = other.row(true, NOW, Budget::request()).today;
            let same_file = slow.row(true, NOW, Budget::request()).today;
            drop_unused();
            finished.send((of_other, same_file)).unwrap();
        });
        // The time only ends a failed run; the gate is still shut when the others answer.
        let answer = others.recv_timeout(Duration::from_secs(20));
        drop(open);
        assert_eq!(answer, Ok((7, 160)), "the others wait for the slow read");
        assert_eq!(standing.join().unwrap(), 150, "the file as it was opened");
    });
    let (row, read) = slow.look(NOW);
    assert_eq!((row.today, read), (160, 0), "the state further on is kept");
}

#[test]
fn the_weight_is_that_of_the_files_held_and_stays_in_the_room() {
    let mut files = Files {
        by_path: BTreeMap::new(),
        weight: 0,
    };
    let state = |inode: u64, len: u64, changed: i64, weight: usize| {
        let mut kept = Kept::new(Stamp {
            file: (1, inode),
            len,
            modified: (changed, 0),
            changed: (changed, 0),
        });
        kept.weight = weight;
        kept
    };
    let (a, b) = (Path::new("a"), Path::new("b"));
    files.put(a, state(1, 100, 10, 10));
    files.put(a, state(1, 200, 20, 30));
    assert_eq!(files.weight, 30, "the replaced entry's weight goes");
    files.put(a, state(1, 100, 10, 10));
    assert_eq!((files.weight, files.by_path[a].stamp.len), (30, 200));
    files.put(a, state(1, 50, 30, 5));
    assert_eq!(
        (files.weight, files.by_path[a].stamp.len),
        (5, 50),
        "shrank"
    );
    // Two readers each saw the room free before either put.
    files.put(b, state(2, 1, 10, ROOM));
    assert_eq!((files.weight, files.by_path.len()), (5, 1));
    files.put(a, state(3, 1, 1, ROOM));
    assert_eq!((files.weight, files.by_path.len()), (ROOM, 1), "replaced");
}
