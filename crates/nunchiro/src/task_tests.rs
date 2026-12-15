use super::{FleetSummary, format_tasks_reply};

#[test]
fn place_rule_reply_does_not_claim_no_open_task() {
    let place = nunchiro_core::ledger::Place::default();
    let out = format_tasks_reply(&[], Some(&place), None, false, false, false);
    assert!(
        out.starts_with("Merge gate here: "),
        "expected place summary line, got: {out:?}"
    );
    assert!(
        !out.contains("No open task."),
        "place-rule reply must not falsely print 'No open task.': {out:?}"
    );
}

#[test]
fn list_reply_still_prints_no_open_task_when_empty() {
    let place = nunchiro_core::ledger::Place::default();
    let out = format_tasks_reply(&[], Some(&place), None, true, false, false);
    assert!(out.starts_with("Merge gate here: "), "{out:?}");
    assert!(out.ends_with("No open task.\n"), "{out:?}");

    let all_places = format_tasks_reply(&[], None, None, true, true, false);
    assert_eq!(all_places, "No open task.\n");
}

#[test]
fn fleet_summary_prints_at_most_two_lines_only_when_linked_machines_exist() {
    let mut place = nunchiro_core::ledger::Place::default();
    let empty_fleet = FleetSummary {
        machines: vec![],
        local: Some(nunchiro_core::machines::meta::LocalMachine {
            label: "This Mac".into(),
            display_name: None,
            local_name: None,
            role_note: None,
            max_workers: None,
            active_workers: 0,
        }),
        health: None,
    };
    let single_mac = format_tasks_reply(&[], Some(&place), Some(&empty_fleet), false, false, false);
    assert!(!single_mac.contains("Default machine:"), "{single_mac:?}");
    assert!(!single_mac.contains("Machines ("), "{single_mac:?}");

    place.default_machine = Some("mbp".into());
    let linked_fleet = FleetSummary {
        machines: vec![nunchiro_core::machines::Status {
            machine: "mbp".into(),
            display_name: None,
            status: "reachable".into(),
            error: None,
            channel: None,
            access: nunchiro_core::machines::LinkAccess::Manual,
            projects: Default::default(),
            role_note: None,
            max_workers: Some(2),
            active_workers: Some(1),
            health: None,
            policy: None,
            folders: Default::default(),
            updating_access: false,
        }],
        local: Some(nunchiro_core::machines::meta::LocalMachine {
            label: "This Mac".into(),
            display_name: None,
            local_name: None,
            role_note: None,
            max_workers: Some(4),
            active_workers: 0,
        }),
        health: None,
    };
    let with_link = format_tasks_reply(&[], Some(&place), Some(&linked_fleet), false, false, false);
    let fleet_lines: Vec<&str> = with_link.lines().skip(1).collect();
    assert_eq!(
        fleet_lines.len(),
        2,
        "expected 2 fleet lines: {with_link:?}"
    );
    assert!(
        fleet_lines[0].starts_with("Machines (new workers: mbp): "),
        "{fleet_lines:?}"
    );
    assert!(fleet_lines[0].contains("mbp 1/2 ready"), "{fleet_lines:?}");
    assert!(
        fleet_lines[1].contains("nunchiro machine list"),
        "{fleet_lines:?}"
    );
}
