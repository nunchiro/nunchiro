use super::*;

struct Fix {
    ledger: Ledger,
    home: PathBuf,
    place: PathBuf,
}
impl Drop for Fix {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

fn fix(name: &str) -> Fix {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-standing-{name}-{}",
        store::new_id().unwrap()
    ));
    let place = home.join("proj");
    std::fs::create_dir_all(&place).unwrap();
    let ledger = Ledger::open(&home);
    ledger.watch("s1").unwrap();
    Fix {
        ledger,
        home,
        place,
    }
}

impl Fix {
    fn task(&self, title: &str) -> String {
        let made = self.ledger.make(&self.place, None, title, &[], false, 1);
        made.unwrap().0.id
    }
    fn seat(&self, task: &str) {
        self.ledger
            .seat_on(task, "s1", "w1", None, 1, &|_| true)
            .unwrap();
    }
    fn stand(&self) -> (Option<String>, Option<u64>) {
        let (task, moves) = self.ledger.standing("s1").unwrap();
        (task.map(|t| t.id), moves)
    }
}

#[test]
fn a_move_away_and_back_does_not_read_as_no_move() {
    let f = fix("aba");
    let (a, b) = (f.task("A"), f.task("B"));
    f.seat(&a);
    let first = f.stand();
    assert_eq!(first.0.as_deref(), Some(a.as_str()));
    f.seat(&b);
    f.seat(&a);
    let back = f.stand();
    assert_eq!(back.0, first.0, "the same task again");
    assert_ne!(back.1, first.1, "but not the same stay on it");
}

#[test]
fn joining_and_leaving_a_task_is_a_move_and_other_writes_are_not() {
    let f = fix("join");
    let a = f.task("A");
    let none = f.stand();
    assert_eq!(none.0, None);
    f.seat(&a);
    let on = f.stand();
    f.ledger
        .change_task_with_wakes(&a, |t, _| {
            t.updated += 1;
            Ok(true)
        })
        .unwrap();
    f.task("other");
    assert_eq!(f.stand(), on, "a write that moves nobody");
    f.ledger
        .change_task_with_wakes(&a, |t, _| {
            t.seats.clear();
            Ok(true)
        })
        .unwrap();
    let off = f.stand();
    assert_eq!(off.0, None);
    assert_ne!(off.1, none.1, "no task again, but it was on one between");
}

#[test]
fn the_owner_taking_the_task_and_handing_it_back_is_a_move() {
    let f = fix("take");
    let a = f.task("A");
    f.seat(&a);
    let before = f.stand();
    for holder in [CustodyHolder::Owner, CustodyHolder::Agent] {
        f.ledger
            .change_task_with_wakes(&a, |t, _| {
                t.custody.holder = holder;
                Ok(true)
            })
            .unwrap();
    }
    let after = f.stand();
    assert_eq!(after.0, before.0);
    assert_ne!(after.1, before.1);
}

#[test]
fn a_watch_keeps_its_number_until_it_ends() {
    let f = fix("watch");
    let a = f.task("A");
    let first = f.stand();
    assert!(first.1.is_some());
    f.ledger.watch("s1").unwrap();
    assert_eq!(f.stand(), first, "watched already");
    f.ledger.watch_only(|s| s != "s1").unwrap();
    f.seat(&a);
    assert_eq!(f.stand(), (Some(a), None));
}

#[test]
fn a_number_is_never_given_twice() {
    let f = fix("counter");
    let a = f.task("A");
    f.seat(&a);
    let first = f.stand().1;
    f.ledger.watch_only(|_| false).unwrap();
    f.ledger.watch("s1").unwrap();
    assert!(f.stand().1 > first, "{first:?}, then {:?}", f.stand().1);
}

#[test]
fn a_session_on_two_tasks_does_not_move_by_itself() {
    let f = fix("both");
    let (a, b) = (f.task("A"), f.task("B"));
    f.seat(&a);
    let both = |t: &mut Task, seats: &[Seat]| t.seats = seats.to_vec();
    let seats = f.ledger.of_seat("s1").unwrap().seats;
    f.ledger
        .change_task_with_wakes(&b, |t, _| {
            both(t, &seats);
            Ok(true)
        })
        .unwrap();
    let on = f.stand();
    for n in 0..20 {
        f.ledger
            .change_task_with_wakes(&b, |t, _| {
                t.updated += 1;
                Ok(true)
            })
            .unwrap();
        assert_eq!(f.stand(), on, "write {n}");
    }
}
