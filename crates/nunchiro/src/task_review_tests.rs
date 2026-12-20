use super::*;

#[test]
fn review_forwards_its_request_key() {
    let args = ["review", "t3", "--request", "review-1"].map(String::from);
    let (Request::Task { item: Some(p), .. }, _) = parse_m2_task(&args).unwrap() else {
        panic!("missing request")
    };
    assert_eq!(p.request_id.as_deref(), Some("review-1"));
}
