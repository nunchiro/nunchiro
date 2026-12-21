use super::{format_meta_confirmation, machines, parse_relay_request, unique_peer_link};
use nunchiro_core::api::{Request, SessionReq};
use nunchiro_core::machines::meta::{Meta, MetaTarget};

#[test]
fn meta_confirmation_formats_this_mac_and_alias_with_role_and_cap() {
    let meta = |role: Option<&str>, max_workers| Meta {
        role_note: role.map(str::to_owned),
        max_workers,
    };
    let mbp = MetaTarget::Alias {
        alias: "mbp".into(),
    };
    assert_eq!(
        format_meta_confirmation(&MetaTarget::ThisMac, &meta(Some("orchestrator"), Some(4))),
        "This Mac  workers:4  orchestrator"
    );
    assert_eq!(
        format_meta_confirmation(&MetaTarget::ThisMac, &Meta::default()),
        "This Mac  workers:unlimited"
    );
    assert_eq!(
        format_meta_confirmation(&mbp, &meta(Some("heavy builds"), None)),
        "mbp  workers:unlimited  heavy builds"
    );
    assert_eq!(
        format_meta_confirmation(&mbp, &meta(None, Some(2))),
        "mbp  workers:2"
    );
}

#[test]
fn relay_rejects_duplicate_keys_in_request_payload() {
    let v = env!("CARGO_PKG_VERSION");
    let ok = format!(r#"{{"version":"{v}","request":{{"op":"list"}}}}"#);
    assert!(matches!(
        parse_relay_request(ok.as_bytes()),
        Ok(Request::Session(SessionReq::List))
    ));
    let dup_op = format!(r#"{{"version":"{v}","request":{{"op":"list","op":"health"}}}}"#);
    assert!(parse_relay_request(dup_op.as_bytes()).is_err());
    let dup_nested = format!(
        r#"{{"version":"{v}","request":{{"op":"forwarded","caller":{{"id":"c","id":"x","project":"/p"}},"request":{{"op":"list"}}}}}}"#
    );
    assert!(parse_relay_request(dup_nested.as_bytes()).is_err());
}

#[test]
fn relay_withholds_ambiguous_links() {
    let link = |alias: &str| machines::policy::LinkView {
        from: "local".into(),
        to: "peer".into(),
        alias: Some(alias.into()),
        access: machines::policy::LinkAccess::ReadOnly,
        transport: "ssh".into(),
        state: "standby".into(),
        editable: true,
    };
    assert!(unique_peer_link(vec![link("alpha"), link("studio")], "peer").is_none());
    assert!(
        unique_peer_link(vec![link("studio")], "peer")
            .unwrap()
            .alias
            .is_none()
    );
}
