//! Paired remote browser refusal tests for bot templates and install approval cards.
use super::*;
use crate::api::{Reply, Request};

#[test]
fn browser_role_refuses_bot_templates_and_install_answer() {
    let c = core("bottemplates");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();

    // Paired browser cannot list or install bot templates.
    for (id, request) in [
        r#"{"op":"bot_templates"}"#,
        r#"{"op":"bot_template_install","target":"morning-chief"}"#,
        r#"{"op":"bot_template_install","item":"item-1","confirmed":true}"#,
    ]
    .into_iter()
    .enumerate()
    {
        let id = (id + 10) as u64;
        let frame = format!(r#"{{"id":{id},"request":{request}}}"#);
        b.send(tungstenite::Message::Text(frame.into())).unwrap();
        assert_eq!(
            reply(&mut b, id)["Err"],
            "not allowed from the browser",
            "{request}"
        );
    }

    // Stage a real OwnerAsk::Install card on the Mac and verify a paired browser cannot answer it.
    let item_id = {
        let mut sessions = c.registry.lock().unwrap();
        match sessions
            .handle(Request::BotTemplateInstall {
                target: Some("morning-chief".into()),
                place: None,
                item: None,
                parts: None,
                confirmed: false,
                import: false,
                review_all: false,
            })
            .unwrap()
        {
            Reply::BotTemplateInstall { item, .. } => item,
            other => panic!("unexpected reply: {other:?}"),
        }
    };

    let answer = format!(
        r#"{{"id":20,"request":{{"op":"answer","item":"{item_id}","answer":{{"type":"allow_once"}},"confirmed":true}}}}"#
    );
    b.send(tungstenite::Message::Text(answer.into())).unwrap();
    assert_eq!(reply(&mut b, 20)["Err"], "answer this on the Mac");
}

#[test]
fn browser_role_refuses_hands_lease_and_step_cards() {
    let c = core("handscards");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();

    let (lease_id, step_id) = {
        let mut sessions = c.registry.lock().unwrap();
        let lease_id = sessions
            .queue
            .ask_owner(
                "sess-h1",
                crate::hands::step::build_lease_card(
                    "sess-h1",
                    "com.apple.TextEdit",
                    "APPLE",
                    Some("TextEdit".into()),
                    Some("edit note"),
                ),
            )
            .unwrap();
        let witness = crate::hands::step::LiveElementWitness {
            app_name: Some("TextEdit".into()),
            window_title: "Draft".into(),
            role: "AXButton".into(),
            title: "Send".into(),
            label: "Send".into(),
            ..Default::default()
        };
        let step_id = sessions
            .queue
            .ask_owner(
                "sess-h1",
                crate::hands::step::build_step_card(
                    "sess-h1",
                    "com.apple.TextEdit",
                    "APPLE",
                    Some("snap-1".into()),
                    &nunchiro_wire::HandVerb::Press { index: 1 },
                    &witness,
                    "a".repeat(64),
                    None,
                ),
            )
            .unwrap();
        (lease_id, step_id)
    };

    for (req_id, card_id) in [(30u64, lease_id.clone()), (31u64, step_id.clone())] {
        let answer = format!(
            r#"{{"id":{req_id},"request":{{"op":"answer","item":"{card_id}","answer":{{"type":"allow_once"}},"confirmed":true}}}}"#
        );
        b.send(tungstenite::Message::Text(answer.into())).unwrap();
        assert_eq!(
            reply(&mut b, req_id)["Err"],
            "answer this on the Mac",
            "paired phone must be refused on Hands card {card_id}"
        );
    }
}

#[test]
fn another_device_names_the_mac_and_may_only_refuse_a_mac_app_lease() {
    let c = core("handsremote");
    let addr = c.enable();
    let token = c.pair(addr, "Phone");
    let mut b = browser_ws(addr, &token).unwrap();
    let hands = |first_use| crate::queue::OwnerAsk::Lease {
        space: "sess-h1".into(),
        host: "Notes".into(),
        note: Some("tidy the notes".into()),
        hands: Some(crate::hands::step::HandsLeaseTarget {
            bundle_id: "com.apple.Notes".into(),
            team_id: "APPLE".into(),
            first_use,
            ..Default::default()
        }),
    };
    let card = c
        .registry
        .lock()
        .unwrap()
        .queue
        .ask_owner("sess-h1", hands(true))
        .unwrap();

    let ask = {
        let sessions = c.registry.lock().unwrap();
        let d = sessions.queue.owner_decision(&card).unwrap();
        crate::queue::view::view(&d, &crate::queue::view::Device::PAIRED)
    };
    assert_eq!(ask.mac, Some(crate::probe::host_display_name()));
    assert_eq!(
        ask.actions,
        [
            crate::queue::view::Action::No,
            crate::queue::view::Action::HandleOnMac
        ]
    );
    assert_eq!(ask.says.as_deref(), Some("tidy the notes"));

    let mut send = |id: u64, answer: &str| {
        let frame = format!(
            r#"{{"id":{id},"request":{{"op":"answer","item":"{card}","answer":{{"type":"{answer}"}},"confirmed":true}}}}"#
        );
        b.send(tungstenite::Message::Text(frame.into())).unwrap();
        reply(&mut b, id)
    };
    assert_eq!(send(40, "allow_once")["Err"], "answer this on the Mac");
    assert!(send(41, "deny").get("Ok").is_some());
    let sessions = c.registry.lock().unwrap();
    assert!(sessions.queue.owner_decision(&card).is_none());
}
