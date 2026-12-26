use super::*;

#[test]
fn a_question_waits_ten_minutes_whatever_the_answer_was() {
    let start = Instant::now();
    let mut kept = Answers::default();
    let app = key("acme/app", "main");
    assert!(due(&mut kept, &app, start));
    assert!(!due(&mut kept, &app, start), "one question at a time");
    // Two checkouts of one repository: its name in other letters, or another default branch recorded.
    for other in [key("Acme/App", "main"), key("acme/app", "trunk")] {
        assert!(!due(&mut kept, &other, start), "{other:?}");
    }
    let last = start + EVERY - Duration::from_secs(1);
    assert!(!due(&mut kept, &app, last));
    assert!(due(&mut kept, &app, start + EVERY));
    assert_eq!(EVERY, Duration::from_secs(600), "PRIVACY.md names it");
}

#[test]
fn at_most_ten_repositories_are_asked_in_ten_minutes() {
    let start = Instant::now();
    let mut kept = Answers::default();
    let repo = |n: usize| key(&format!("acme/app{n}"), "main");
    for n in 0..pr_live::MAX_REPOS {
        assert!(due(&mut kept, &repo(n), start), "{n}");
    }
    let more = repo(pr_live::MAX_REPOS);
    assert!(!due(&mut kept, &more, start));
    // It takes the first place that ends.
    assert!(due(&mut kept, &more, start + EVERY));
    assert_eq!(pr_live::MAX_REPOS, 10);
}

#[test]
fn output_that_is_no_list_is_an_error() {
    for out in ["", "{}", "[{\"number\":1}]", "gh: not a list"] {
        assert!(parse("acme/app", "main", out.as_bytes()).is_err(), "{out}");
    }
    assert_eq!(parse("acme/app", "main", b"[]"), Ok(Heads::new()));
}
