use super::*;

#[test]
fn a_question_waits_ten_minutes_whatever_the_answer_was() {
    let start = Instant::now();
    let mut kept = Kept::default();
    assert!(kept.due(start));
    assert!(!kept.due(start), "one question at a time");
    assert!(!kept.due(start + EVERY - Duration::from_secs(1)));
    assert!(kept.due(start + EVERY));
    assert_eq!(EVERY, Duration::from_secs(600), "PRIVACY.md names it");
}

#[test]
fn output_that_is_no_list_is_an_error() {
    for out in ["", "{}", "[{\"number\":1}]", "gh: not a list"] {
        assert!(parse("acme/app", "main", out.as_bytes()).is_err(), "{out}");
    }
    assert_eq!(parse("acme/app", "main", b"[]"), Ok(Heads::new()));
}
