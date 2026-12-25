use super::*;

#[test]
fn a_failed_question_keeps_the_answer_and_is_asked_again_sooner() {
    let start = Instant::now();
    let heads = Heads::from([("a".repeat(40), 12)]);
    let mut kept = Kept::default();
    assert!(kept.due(start));
    assert!(!kept.due(start), "one question at a time");
    kept.take(Ok(heads.clone()), start);
    assert!(!kept.due(start + EVERY - Duration::from_secs(1)));
    let again = start + EVERY;
    assert!(kept.due(again));
    kept.take(Err("no network".into()), again);
    assert_eq!(kept.heads, heads);
    assert!(!kept.due(again + AFTER_ERROR - Duration::from_secs(1)));
    assert!(kept.due(again + AFTER_ERROR));
}

#[test]
fn output_that_is_no_list_is_an_error() {
    for out in ["", "{}", "[{\"number\":1}]", "gh: not a list"] {
        assert!(parse("acme/app", "main", out.as_bytes()).is_err(), "{out}");
    }
    assert_eq!(parse("acme/app", "main", b"[]"), Ok(Heads::new()));
}
