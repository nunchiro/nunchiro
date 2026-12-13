use super::schema_impl::{HandsRefusalCodeMirror, HandsReplyMirror, HandsReqMirror};
use super::{HandsRefusalCode, HandsReply, HandsReq};
use serde_json::to_string;

#[test]
fn real_types_and_schema_mirrors_serialize_byte_equally() {
    assert_eq!(
        to_string(&HandsReq::Ping).unwrap(),
        to_string(&HandsReqMirror::Ping).unwrap()
    );
    assert_eq!(
        to_string(&HandsReq::Status).unwrap(),
        to_string(&HandsReqMirror::Status).unwrap()
    );
    for target in [None, Some("com.apple.Finder".to_string())] {
        assert_eq!(
            to_string(&HandsReq::Capabilities {
                target: target.clone()
            })
            .unwrap(),
            to_string(&HandsReqMirror::Capabilities { target }).unwrap(),
        );
    }

    assert_eq!(
        to_string(&HandsReply::Pong {
            protocol_version: 1
        })
        .unwrap(),
        to_string(&HandsReplyMirror::Pong {
            protocol_version: 1
        })
        .unwrap(),
    );
    for hv in [None, Some("0.1.0".to_string())] {
        assert_eq!(
            to_string(&HandsReply::Status {
                available: true,
                helper_version: hv.clone(),
                granted_apps: vec!["a".into()],
            })
            .unwrap(),
            to_string(&HandsReplyMirror::Status {
                available: true,
                helper_version: hv,
                granted_apps: vec!["a".into()],
            })
            .unwrap(),
        );
    }
    for target in [None, Some("com.apple.TextEdit".to_string())] {
        assert_eq!(
            to_string(&HandsReply::Capabilities {
                protocol_version: 1,
                ops: vec!["hands_ping".into()],
                target: target.clone(),
                supported: true,
            })
            .unwrap(),
            to_string(&HandsReplyMirror::Capabilities {
                protocol_version: 1,
                ops: vec!["hands_ping".into()],
                target,
                supported: true,
            })
            .unwrap(),
        );
    }

    let codes = [
        (
            HandsRefusalCode::HelperOffline,
            HandsRefusalCodeMirror::HelperOffline,
        ),
        (
            HandsRefusalCode::LocalOnly,
            HandsRefusalCodeMirror::LocalOnly,
        ),
        (
            HandsRefusalCode::PermissionDenied,
            HandsRefusalCodeMirror::PermissionDenied,
        ),
        (
            HandsRefusalCode::AppNotAllowed,
            HandsRefusalCodeMirror::AppNotAllowed,
        ),
        (
            HandsRefusalCode::UnsupportedOp,
            HandsRefusalCodeMirror::UnsupportedOp,
        ),
    ];
    for (real, mirror) in codes {
        assert_eq!(to_string(&real).unwrap(), to_string(&mirror).unwrap());
    }
}
