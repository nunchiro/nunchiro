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
    Fix {
        ledger: Ledger::open(&home),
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
    fn edit(&self, task: &str, edit: impl FnOnce(&mut Task)) {
        self.ledger
            .change_task_with_wakes(task, |t, _| {
                edit(t);
                Ok(true)
            })
            .unwrap();
    }
    /// Whether `act` raises the number of `of`.
    fn moves(&self, of: &str, act: impl FnOnce()) -> bool {
        let before = self.ledger.number(of);
        act();
        self.ledger.number(of) > before
    }
}

#[test]
fn each_change_of_the_open_task_or_its_holder_raises_the_workers_number() {
    let f = fix("task");
    let (a, b) = (f.task("A"), f.task("B"));
    assert!(f.moves("s1", || f.seat(&a)), "joins");
    assert!(f.moves("s1", || f.seat(&b)), "moves");
    assert!(f.moves("s1", || f.seat(&a)), "and back");
    for holder in [CustodyHolder::Owner, CustodyHolder::Agent] {
        assert!(f.moves("s1", || f.edit(&a, |t| t.custody.holder = holder)));
    }
    let seats = f.ledger.of_seat("s1").unwrap().seats;
    let other = || {
        f.edit(&a, |t| t.updated += 1);
        f.edit(&b, |t| t.seats = seats);
        f.edit(&b, |t| t.updated += 1);
        f.task("C");
    };
    assert!(!f.moves("s1", other), "a write that moves nobody");
    assert!(f.moves("s1", || f.edit(&a, |t| t.seats.clear())), "leaves");
}

#[test]
fn each_change_of_the_lead_raises_the_number_of_its_place() {
    let f = fix("lead");
    let place = f.place.to_string_lossy().into_owned();
    let lead = |id: &str| {
        let set = |p: &mut Place| {
            p.coordinator = Some(id.into());
            Ok(())
        };
        f.ledger.set_rule(&f.place, set).unwrap();
    };
    assert!(f.moves(&place, || lead("l1")));
    assert!(f.moves(&place, || lead("l2")));
    assert!(f.moves(&place, || lead("l1")), "away and back");
    assert!(!f.moves(&place, || lead("l1")));
    assert!(f.moves(&place, Ledger::raise_all), "files put back by hand");
}
