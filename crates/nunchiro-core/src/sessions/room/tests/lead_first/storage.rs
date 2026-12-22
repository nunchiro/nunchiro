//! The questions file: a write that fails, a file that cannot be read, and the limits.
use super::lead_first::faults::{Save, save};
use super::*;

#[test]
fn a_question_that_cannot_be_saved_takes_todays_path() {
    let (mut f, lead, worker, _) = led("lf-nosave");
    save(Save::Fails);
    let got = asks_for(&mut f, &worker, "Which port?");
    save(Save::Works);
    assert_eq!(got, None);
    assert_eq!(questions(&f, &worker), 1, "the worker's own question");
    restart(&mut f);
    pass(&mut f);
    assert!(cards(&f).is_empty() && check(&mut f, &lead).is_empty());
    let (mut f, lead, worker, task) = led("lf-nosave-task");
    save(Save::Fails);
    task_ask(&mut f, &worker, &task);
    save(Save::Works);
    assert_eq!(cards(&f).len(), 1, "the card of today");
    assert!(check(&mut f, &lead).is_empty());
}
#[test]
fn a_save_that_reports_an_error_after_it_worked_counts() {
    let (mut f, lead, worker, _) = led("lf-saved");
    save(Save::FailsAfter);
    let ask = asks_for(&mut f, &worker, "Which port?");
    save(Save::Works);
    let ask = ask.expect("the file holds the question");
    restart(&mut f);
    pass(&mut f);
    reply(&mut f, &lead, &ask, "9090").unwrap();
    assert_eq!(answers(&f, &worker).len(), 1);
}
#[test]
fn nothing_happens_before_its_save_is_certain() {
    let (mut f, lead, worker, _) = led("lf-unsaved");
    let ask = asks(&mut f, &worker);
    let before = log(&f).len();
    for body in ["9090", "ask the owner"] {
        save(Save::Fails);
        let got = reply(&mut f, &lead, &ask, body);
        save(Save::Works);
        assert!(got.is_err(), "{body}");
        assert_eq!((log(&f).len(), cards(&f).len()), (before, 0), "{body}");
        assert_eq!(at(&f), "lead");
    }
    reply(&mut f, &lead, &ask, "9090").unwrap();
    assert_eq!(answers(&f, &worker).len(), 1);

    let (mut f, lead, worker, _) = led("lf-unsaved-owner");
    let ask = asks(&mut f, &worker);
    reply(&mut f, &lead, &ask, "ask the owner").unwrap();
    let card = cards(&f)[0].0.clone();
    save(Save::Fails);
    let got = owner(&mut f, &card, Answer::Choose { index: 1 });
    save(Save::Works);
    assert!(got.is_err() && answers(&f, &worker).is_empty());
    owner(&mut f, &card, Answer::Choose { index: 1 }).unwrap();
    assert_eq!(answers(&f, &worker).len(), 1);
}
#[test]
fn a_file_that_cannot_be_read_gives_the_lead_no_answer() {
    let (mut f, lead, worker, _) = led("lf-unread");
    let ask = asks(&mut f, &worker);
    let (file, away) = (questions_file(&f.home), f.home.join("away"));
    fs::rename(&file, &away).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(reply(&mut f, &lead, &ask, "ask the owner").is_err());
    assert!(reply(&mut f, &lead, &ask, "9090").is_err());
    pass(&mut f);
    assert!(reply(&mut f, &lead, &ask, "9090").is_err());
    fs::remove_dir(&file).unwrap();
    fs::rename(&away, &file).unwrap();
    pass(&mut f);
    reply(&mut f, &lead, &ask, "9090").unwrap();
    assert_eq!(answers(&f, &worker).len(), 1);
}
#[test]
fn the_file_never_grows_past_what_can_be_read() {
    let (mut f, _, worker, _) = led("lf-limit");
    asks(&mut f, &worker);
    let one = f.core.room.lead.list[0].clone();
    let more = |n: usize, text: &str| {
        let mut a = one.clone();
        a.ask.id = format!("lf-{}", new_event());
        a.ask.text = format!("{n} {text}");
        a
    };
    let list = &mut f.core.room.lead.list;
    list.extend((1..256).map(|n| more(n, "short")));
    assert_eq!(asks_for(&mut f, &worker, "One more?"), None, "256 open");
    let list = &mut f.core.room.lead.list;
    list.truncate(1);
    list.extend((1..220).map(|n| more(n, &"x".repeat(3700))));
    assert_eq!(asks_for(&mut f, &worker, "One more?"), None, "too large");
    f.core.room.lead.list.truncate(100);
    asks_for(&mut f, &worker, "One more?").expect("room again");
    let size = fs::metadata(questions_file(&f.home)).unwrap().len();
    assert!(size < 900 * 1024, "{size}");
}
#[test]
fn a_question_too_large_for_a_card_takes_todays_path() {
    let (mut f, _, worker, _) = led("lf-large");
    let large = "long ".repeat(1000);
    assert_eq!(asks_for(&mut f, &worker, &large), None);
    assert!(log(&f).is_empty());
}
/// The same question again, and neither its record nor its end can be saved: the room's word counts.
#[test]
fn a_withdrawn_question_whose_record_stays_is_nobodys_to_answer() {
    let (mut f, lead, worker, _) = led("lf-stays");
    let ask = asks(&mut f, &worker);
    save(Save::Fails);
    let again = asks_for(&mut f, &worker, "Which port?");
    let refused = reply(&mut f, &lead, &ask, "9090");
    save(Save::Works);
    assert_eq!((again, questions(&f, &worker)), (None, 1), "its own card");
    assert!(refused.is_err() && reply(&mut f, &lead, &ask, "9090").is_err());
    pass(&mut f);
    assert!(cards(&f).is_empty() && answers(&f, &worker).is_empty());
    assert!(f.core.room.lead.list.is_empty());
}
