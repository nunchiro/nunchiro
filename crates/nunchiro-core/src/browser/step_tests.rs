//! Witnessed Steps, Leases and the Pay hand-off (`browser::step`): the card is made of what the app saw, a yes runs one
//! verb once, a payment never gets a yes, cards expire as No, and the verb never waits for the owner.
use super::*;
use crate::api::{Reply, Request};
use crate::queue::Answer;
use std::time::Duration;

fn temp(tag: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!("nunchiro-step-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    home
}

/// The smallest PNG the core keeps: the signature and a few bytes.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nstep";
fn png_b64() -> String {
    crate::images::encode(PNG)
}
const STATE: &str = "aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11aa11";

fn bound(hosts: &[&str]) -> ProfileRef {
    ProfileRef {
        id: "shop".into(),
        epoch: 1,
        hosts: hosts.iter().map(|h| h.to_string()).collect(),
    }
}

fn step_answer(fields: usize) -> Value {
    json!({"step": {
        "label": "Send\u{200B} now",
        "fields": (0..fields).map(|i| json!({"label": format!("f{i}"), "value": "v"})).collect::<Vec<_>>(),
        "png": png_b64(),
        "state": STATE,
        "url": "https://mail.example.com/compose",
    }})
}

#[test]
fn step_card_holds_what_the_app_saw_and_the_bot_note_apart() {
    let home = temp("card");
    let verb = Verb::Click { index: 5 };
    let card = card_of(
        &home,
        "s1",
        &verb,
        Some("  sends the\nreport "),
        None,
        &step_answer(30),
    )
    .unwrap()
    .expect("a commit answer raises a Step");
    let OwnerAsk::Step {
        space,
        label,
        fields,
        shot,
        state,
        note,
        url,
        ..
    } = &card
    else {
        panic!("not a Step: {card:?}");
    };
    assert_eq!(space, "s1");
    assert_eq!(label, "Send now", "hidden characters never reach the card");
    assert_eq!(fields.len(), FIELDS_MAX, "at most 20 fields");
    assert_eq!(state, STATE);
    assert_eq!(url, "https://mail.example.com/compose");
    assert_eq!(
        note.as_deref(),
        Some("sends the report"),
        "the bot's line, one line, kept apart"
    );
    assert_eq!(
        shot_b64(&home, shot).unwrap(),
        png_b64(),
        "the crop is kept for the owner's card"
    );
    // The agent hears the core's words only: no picture, no field, no page text.
    let told = told(&card, "c1").to_string();
    assert!(
        told.contains("OWNER_ASKED") && told.contains("c1"),
        "{told}"
    );
    assert!(
        !told.contains(&png_b64()) && !told.contains("f0") && !told.contains("Send"),
        "{told}"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn step_with_no_state_or_no_png_is_refused_not_raised() {
    let home = temp("nostate");
    let verb = Verb::Press {
        key: "Enter".into(),
    };
    let mut r = step_answer(1);
    r["step"]["state"] = "".into();
    assert!(card_of(&home, "s1", &verb, None, None, &r).is_err());
    let mut r = step_answer(1);
    r["step"]["png"] = crate::images::encode(b"GIF89a").into();
    assert!(card_of(&home, "s1", &verb, None, None, &r).is_err());
    // An answer that is neither a step nor a pay is the verb's own: no card.
    assert!(
        card_of(&home, "s1", &verb, None, None, &json!({"done": "pressed"}))
            .unwrap()
            .is_none()
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn yes_runs_the_same_verb_once_with_its_state_hash() {
    let home = temp("spend");
    let click = Verb::Click { index: 5 };
    approve(&home, "s1", &click, STATE, 1_000);
    assert_eq!(
        grant(&home, "s2", &click, 1_001).0,
        None,
        "another seat's verb"
    );
    assert_eq!(
        grant(&home, "s1", &Verb::Click { index: 6 }, 1_001).0,
        None,
        "another element"
    );
    assert_eq!(grant(&home, "s1", &click, 1_002).0.as_deref(), Some(STATE));
    assert_eq!(
        grant(&home, "s1", &click, 1_003).0,
        None,
        "a yes spends once"
    );
    approve(&home, "s1", &click, STATE, 1_000);
    assert_eq!(
        grant(&home, "s1", &click, 1_000 + STEP_SPEND_MS).0,
        None,
        "a yes not used in time lapses"
    );
}

#[test]
fn pay_raises_a_handoff_whose_link_is_the_bare_https_page_on_the_profile_hosts() {
    let home = temp("pay");
    let verb = Verb::Click { index: 9 };
    let pay = |url: &str, p: Option<&ProfileRef>| {
        card_of(
            &home,
            "s1",
            &verb,
            None,
            p,
            &json!({"pay": {"label": "Buy now", "url": url}}),
        )
        .unwrap()
        .unwrap()
    };
    let shop = bound(&["example.com"]);
    let OwnerAsk::Handoff {
        reason,
        link,
        host,
        label,
        ..
    } = pay("https://shop.example.com/checkout?cart=77#pay", Some(&shop))
    else {
        panic!("not a hand-off");
    };
    assert_eq!(reason, HandoffReason::Pay);
    assert_eq!(
        link.as_deref(),
        Some("https://shop.example.com/checkout"),
        "no query, no fragment"
    );
    assert_eq!(
        (host.as_str(), label.as_str()),
        ("shop.example.com", "Buy now")
    );
    for (url, p) in [
        ("http://shop.example.com/checkout", Some(&shop)),
        ("https://evil.test/checkout", Some(&shop)),
        ("https://badexample.com/", Some(&shop)),
        ("https://user@shop.example.com/", Some(&shop)),
        ("https://shop.example.com/checkout", None),
    ] {
        let OwnerAsk::Handoff { link, .. } = pay(url, p) else {
            panic!()
        };
        assert_eq!(
            link, None,
            "{url}: no link off https or off the profile's hosts"
        );
    }
    assert!(
        told(&pay("https://shop.example.com/", Some(&shop)), "c")
            .to_string()
            .contains("USER_IN_CONTROL")
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn lease_covers_one_listed_host_of_a_bound_profile() {
    let shop = bound(&["example.com"]);
    assert_eq!(
        lease_card("s1", "example.com", None, None).unwrap_err(),
        LEASE_UNBOUND
    );
    assert!(
        lease_card("s1", "evil.test", None, Some(&shop))
            .unwrap_err()
            .starts_with("off_profile:")
    );
    let OwnerAsk::Lease { host, note, .. } =
        lease_card("s1", "App.Example.com", Some("tidy the inbox"), Some(&shop)).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        (host.as_str(), note.as_deref()),
        ("app.example.com", Some("tidy the inbox"))
    );
    assert!(
        lease_sentence("app.example.com").contains("30 minutes")
            && lease_sentence("x").contains("20 actions")
    );
}

#[test]
fn lease_spends_one_action_per_acting_verb_and_ends_on_take_control() {
    let home = temp("lease");
    lease(&home, "s1", "example.com", 0);
    let fill = Verb::Fill {
        index: 1,
        text: "x".into(),
    };
    assert_eq!(
        grant(
            &home,
            "s1",
            &Verb::Snapshot {
                tree: false,
                full: false
            },
            1
        )
        .1,
        None,
        "reading needs no lease"
    );
    for _ in 0..LEASE_ACTIONS {
        assert_eq!(
            grant(&home, "s1", &fill, 1).1.as_deref(),
            Some("example.com")
        );
    }
    assert_eq!(grant(&home, "s1", &fill, 1).1, None, "at most 20 actions");
    lease(&home, "s1", "example.com", 0);
    assert_eq!(
        grant(&home, "s1", &fill, LEASE_MS).1,
        None,
        "at most 30 minutes"
    );
    lease(&home, "s1", "example.com", 0);
    assert!(end(&home, "s1"), "take control ends it");
    assert_eq!(grant(&home, "s1", &fill, 1).1, None);
}

/// A fake app that answers each job of `space` with `answer`, `n` times; returns the jobs it saw.
fn app(home: PathBuf, n: usize, answer: Value) -> std::thread::JoinHandle<Vec<super::super::Job>> {
    std::thread::spawn(move || {
        let mut seen = vec![];
        while seen.len() < n {
            if let Some(job) = super::super::next(&home, Duration::from_millis(200)) {
                super::super::finish(&home, job.id, Ok(answer.clone()));
                seen.push(job);
            }
        }
        seen
    })
}

#[test]
fn a_commit_raises_a_card_and_returns_at_once_so_the_seat_rests() {
    let home = temp("rest");
    assert!(super::super::next(&home, Duration::ZERO).is_none()); // the app is attached
    let fake = app(home.clone(), 1, step_answer(2));
    let mut raised = None;
    let request = Request::Browser {
        verb: Verb::Click { index: 5 },
        note: Some("send it".into()),
    };
    let started = std::time::Instant::now();
    let reply = super::super::serve_checked(
        &home,
        false,
        &request,
        || Ok(("s1".into(), None)),
        |space, ask| {
            raised = Some((space.to_string(), ask));
            Ok("card-1".into())
        },
    )
    .unwrap()
    .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the verb never waits for the owner"
    );
    let Reply::Browser { result } = reply else {
        panic!()
    };
    assert_eq!(result["card"], "card-1");
    let (space, ask) = raised.expect("a Step card was raised");
    assert_eq!(space, "s1");
    assert!(matches!(ask, OwnerAsk::Step { ref note, .. } if note.as_deref() == Some("send it")));
    assert!(
        fake.join().unwrap()[0].witness.is_none(),
        "no yes yet: the app got no state to run on"
    );
    // Nothing of the seat's is held in the browser broker while the card waits.
    let b = super::super::broker(&home);
    let s = b.state.lock().unwrap();
    assert!(s.waiting.is_empty() && s.queue.is_empty() && s.taken.is_empty());
    drop(s);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn after_a_yes_the_same_verb_carries_the_state_hash_to_the_app_once() {
    let home = temp("witness");
    assert!(super::super::next(&home, Duration::ZERO).is_none());
    approve(
        &home,
        "s1",
        &Verb::Click { index: 5 },
        STATE,
        crate::queue::now_ms(),
    );
    let fake = app(home.clone(), 2, json!({"done": "clicked [5] Send"}));
    let request = Request::Browser {
        verb: Verb::Click { index: 5 },
        note: None,
    };
    for _ in 0..2 {
        super::super::serve_checked(
            &home,
            false,
            &request,
            || Ok(("s1".into(), None)),
            |_, _| panic!("no card for a verb that ran"),
        )
        .unwrap()
        .unwrap();
    }
    let jobs = fake.join().unwrap();
    assert_eq!(jobs[0].witness.as_deref(), Some(STATE));
    assert_eq!(jobs[1].witness, None, "the yes was spent by the first run");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn only_the_app_ends_a_lease_on_take_control() {
    let home = temp("taken");
    lease(&home, "s1", "example.com", crate::queue::now_ms());
    let taken = Request::BrowserTaken { space: "s1".into() };
    let none = |_: &str, _: OwnerAsk| -> Result<String, String> { unreachable!() };
    assert!(
        super::super::serve_checked(&home, false, &taken, || unreachable!(), none)
            .unwrap()
            .is_err()
    );
    assert!(
        lease_of(&home, "s1", crate::queue::now_ms()).is_some(),
        "a session cannot end it"
    );
    assert!(
        super::super::serve_checked(&home, true, &taken, || unreachable!(), none)
            .unwrap()
            .is_ok()
    );
    assert!(lease_of(&home, "s1", crate::queue::now_ms()).is_none());
}

fn core(tag: &str) -> (PathBuf, crate::sessions::Sessions) {
    let home = temp(tag);
    let core = crate::sessions::Sessions::open(&home).unwrap();
    (home, core)
}

fn step_card(space: &str) -> OwnerAsk {
    OwnerAsk::Step {
        space: space.into(),
        verb: Verb::Click { index: 5 },
        label: "Send".into(),
        fields: vec![],
        url: "https://mail.example.com/".into(),
        shot: "0".repeat(64),
        state: STATE.into(),
        note: None,
    }
}

#[test]
fn step_and_lease_cards_expire_as_no_after_30_minutes() {
    let (home, mut core) = core("expire");
    core.queue.ask_owner("s1", step_card("s1")).unwrap();
    core.queue
        .ask_owner(
            "s2",
            OwnerAsk::Lease {
                space: "s2".into(),
                host: "example.com".into(),
                note: None,
            },
        )
        .unwrap();
    let at = core.queue.owner_items()[0].observed_at;
    expire_cards(&mut core, at + STEP_EXPIRE_MS - 1_000);
    assert_eq!(core.queue.owner_items().len(), 2);
    expire_cards(&mut core, at + STEP_EXPIRE_MS + 1_000);
    assert!(
        core.queue.owner_items().is_empty(),
        "unanswered for 30 minutes: No"
    );
    assert_eq!(
        grant(&home, "s1", &Verb::Click { index: 5 }, at).0,
        None,
        "an expired card leaves no yes"
    );
    // The exact outward cards keep their own clocks.
    assert_eq!(
        (
            crate::outbox::EXPIRE_MS,
            crate::outbox::UNDO_MS,
            crate::outbox::SPEND_MS
        ),
        (24 * 60 * 60 * 1000, 10_000, 10 * 60 * 1000)
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_yes_on_a_step_card_approves_its_verb_and_a_pay_handoff_has_no_yes() {
    let (home, mut core) = core("answer");
    let id = core.queue.ask_owner("s1", step_card("s1")).unwrap();
    let answer = |core: &mut crate::sessions::Sessions, item: &str, answer: Answer, confirmed| {
        core.handle(Request::Answer {
            item: item.into(),
            answer,
            confirmed,
        })
    };
    assert!(
        answer(&mut core, &id, Answer::AllowOnce, false).is_err(),
        "a yes comes from the card only"
    );
    answer(&mut core, &id, Answer::AllowOnce, true).unwrap();
    assert!(core.queue.owner_items().is_empty());
    assert_eq!(
        grant(
            &home,
            "s1",
            &Verb::Click { index: 5 },
            crate::queue::now_ms()
        )
        .0
        .as_deref(),
        Some(STATE)
    );

    let pay = OwnerAsk::Handoff {
        space: "s1".into(),
        reason: HandoffReason::Pay,
        label: "Buy".into(),
        host: "shop.example.com".into(),
        link: None,
    };
    let id = core.queue.ask_owner("s1", pay).unwrap();
    assert_eq!(
        answer(&mut core, &id, Answer::AllowOnce, true).unwrap_err(),
        PAY_NO_YES
    );
    assert_eq!(
        core.queue.owner_items().len(),
        1,
        "a refused yes changes nothing"
    );
    answer(&mut core, &id, Answer::Deny, false).unwrap();
    assert!(
        core.queue.owner_items().is_empty(),
        "the owner closes the row"
    );
    let _ = std::fs::remove_dir_all(&home);
}
