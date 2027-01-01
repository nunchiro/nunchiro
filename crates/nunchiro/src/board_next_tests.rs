use super::{HELP, format_next, parse_next};
use nunchiro_core::api::{Reply, Request};
use serde_json::Value;

#[test]
fn board_next_parses_request_and_optional_project() {
    let req = parse_next(&["--request", "1", "--project", "."]).unwrap();
    let Request::Task {
        operation,
        project,
        item: Some(p),
        ..
    } = req
    else {
        panic!("expected task request");
    };
    assert_eq!(operation, "next");
    assert_eq!(p.request_id.as_deref(), Some("1"));
    assert!(project.unwrap().is_absolute());
    assert!(parse_next(&[]).is_err());
    assert!(parse_next(&["--request", "0"]).is_err());
    assert!(parse_next(&["--request", "abc"]).is_err());
    assert!(parse_next(&["--request", "1", "--request", "2"]).is_err());
    assert!(parse_next(&["--request", "1", "--bogus"]).is_err());
    assert!(parse_next(&["extra"]).is_err());
    assert!(HELP.contains("nunchiro board next --request <n>"));
}

#[test]
fn older_core_needs_update_and_empty_queue_returns_none() {
    assert_eq!(
        format_next(
            Ok(Reply::Text {
                text: "no ready task".into()
            }),
            false
        )
        .unwrap(),
        Value::String("no ready task".into())
    );
    assert_eq!(
        format_next(
            Ok(Reply::Text {
                text: "no ready task".into()
            }),
            true
        )
        .unwrap(),
        Value::Null
    );
    for old in [
        "unknown task operation",
        "--request is only supported on task new, task settle, task staff and task review",
    ] {
        for json in [false, true] {
            assert!(
                format_next(Err(old.into()), json)
                    .unwrap_err()
                    .contains("newer Nunchiro")
            );
        }
    }
    assert!(format_next(Err("builder already holds an open task seat".into()), false).is_err());
    let took = format_next(
        Ok(Reply::Text {
            text: "Took t1: Ship".into(),
        }),
        false,
    )
    .unwrap();
    assert_eq!(took, Value::String("Took t1: Ship".into()));
    let took_json = format_next(
        Ok(Reply::Text {
            text: "Took t1: Ship".into(),
        }),
        true,
    )
    .unwrap();
    assert_eq!(took_json["text"], "Took t1: Ship");
}
