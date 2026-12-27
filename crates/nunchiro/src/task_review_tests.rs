use super::*;

#[test]
fn review_forwards_its_request_key() {
    let args = ["review", "t3", "--request", "review-1"].map(String::from);
    let (Request::Task { item: Some(p), .. }, _) = parse_m2_task(&args).unwrap() else {
        panic!("missing request")
    };
    assert_eq!(p.request_id.as_deref(), Some("review-1"));
}

#[test]
fn a_wait_takes_the_lines_of_the_card_and_a_note_its_text() {
    let words = [
        "wait",
        "t3",
        "--on",
        "other",
        "--now",
        "The build runs",
        "--next",
        "",
    ];
    let (req, _) = parse_m2_task(&words.map(String::from)).unwrap();
    let Request::Task { item: Some(p), .. } = req else {
        panic!("expected task");
    };
    assert_eq!(
        (p.goal, p.now.as_deref(), p.next.as_deref()),
        (None, Some("The build runs"), Some(""))
    );
    let (req, _) =
        parse_m2_task(&["note", "t3", "One list: a field loses reasons"].map(String::from))
            .unwrap();
    let Request::Task {
        operation,
        id,
        text,
        ..
    } = req
    else {
        panic!("expected task");
    };
    assert_eq!((operation.as_str(), id.as_deref()), ("note", Some("t3")));
    assert_eq!(text, "One list: a field loses reasons");
    let goal = ItemParams {
        goal: Some("Why".into()),
        ..Default::default()
    };
    let done = new_item_params("done", goal, None).unwrap();
    assert_eq!(done.unwrap().goal.as_deref(), Some("Why"));
}
