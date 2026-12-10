use super::super::Schedules;
use super::super::dst::{DstKind, next_fire_dst, resolve_local_wall_secs};
use super::{known, make_run, temp_home};

fn civil_day(y: i64, m: i64, d: i64) -> i64 {
    crate::usage::days_from_civil(y, m, d)
}

/// Synthetic America/New_York 2026 offset function:
/// - Spring forward: 2026-03-08 07:00 UTC (02:00 EST -> 03:00 EDT), -5h -> -4h.
/// - Fall back:      2026-11-01 06:00 UTC (02:00 EDT -> 01:00 EST), -4h -> -5h.
fn ny_2026_offset(utc_secs: i64) -> i64 {
    let spring = civil_day(2026, 3, 8) * 86_400 + 7 * 3_600;
    let fall = civil_day(2026, 11, 1) * 86_400 + 6 * 3_600;
    if utc_secs >= spring && utc_secs < fall {
        -4 * 3_600
    } else {
        -5 * 3_600
    }
}

#[test]
fn spring_forward_gap_shifts_once_to_first_valid_instant() {
    let spring_day = civil_day(2026, 3, 8);
    let transition_utc = spring_day * 86_400 + 7 * 3_600; // 03:00 EDT

    // 02:30 local does not exist on 2026-03-08 -> shifts to 03:00 EDT (07:00 UTC).
    let (resolved, kind) = resolve_local_wall_secs(spring_day, 2 * 60 + 30, &ny_2026_offset);
    assert_eq!(resolved, transition_utc);
    assert_eq!(kind, DstKind::SpringForwardShifted);

    // Calling next_fire_dst before the gap lands on 07:00 UTC once.
    let before_ms = ((transition_utc - 3_600) as u64) * 1000;
    let first = next_fire_dst("02:30", &[], before_ms, &ny_2026_offset).unwrap();
    assert_eq!(first.utc_ms, (transition_utc as u64) * 1000);
    assert_eq!(first.kind, DstKind::SpringForwardShifted);

    // Immediately after firing at 07:00 UTC, next fire advances to next day's 02:30 EDT (06:30 UTC).
    let next = next_fire_dst("02:30", &[], first.utc_ms, &ny_2026_offset).unwrap();
    let expected_next = (civil_day(2026, 3, 9) * 86_400 + 6 * 3_600 + 1_800) as u64 * 1000;
    assert_eq!(next.utc_ms, expected_next);
    assert_eq!(next.kind, DstKind::Exact);
}

#[test]
fn fall_back_overlap_fires_once_at_first_occurrence_never_twice() {
    let fall_day = civil_day(2026, 11, 1);
    let first_0130_utc = fall_day * 86_400 + 5 * 3_600 + 1_800; // 01:30 EDT (-4h)
    let second_0130_utc = fall_day * 86_400 + 6 * 3_600 + 1_800; // 01:30 EST (-5h)

    let (resolved, kind) = resolve_local_wall_secs(fall_day, 90, &ny_2026_offset);
    assert_eq!(resolved, first_0130_utc);
    assert_eq!(kind, DstKind::FallBackFirst);

    // Before first 01:30 EDT: schedules first occurrence.
    let before_ms = ((first_0130_utc - 1_800) as u64) * 1000;
    let first = next_fire_dst("01:30", &[], before_ms, &ny_2026_offset).unwrap();
    assert_eq!(first.utc_ms, (first_0130_utc as u64) * 1000);
    assert_eq!(first.kind, DstKind::FallBackFirst);

    // At/after first 01:30 EDT (even BEFORE second 01:30 EST!): jumps straight to next day's 01:30 EST!
    let next = next_fire_dst("01:30", &[], first.utc_ms, &ny_2026_offset).unwrap();
    assert_ne!(next.utc_ms, (second_0130_utc as u64) * 1000);
    let expected_next = (civil_day(2026, 11, 2) * 86_400 + 6 * 3_600 + 1_800) as u64 * 1000;
    assert_eq!(next.utc_ms, expected_next);
    assert_eq!(next.kind, DstKind::Exact);
}

#[test]
fn half_hour_dst_transition_resolves_explicitly() {
    // Lord Howe Island style: +10:30 -> +11:00 spring forward at 2026-10-04 02:00 (+10:30 = 2026-10-03 15:30 UTC).
    let transition = civil_day(2026, 10, 3) * 86_400 + 15 * 3_600 + 1_800;
    let lhi = |utc: i64| {
        if utc >= transition {
            11 * 3_600
        } else {
            10 * 3_600 + 1_800
        }
    };
    let (resolved, kind) = resolve_local_wall_secs(civil_day(2026, 10, 4), 2 * 60 + 15, &lhi);
    assert_eq!(resolved, transition);
    assert_eq!(kind, DstKind::SpringForwardShifted);
}

#[test]
fn schedules_take_due_respects_fall_back_and_spring_forward_without_double_fire() {
    let dir = temp_home("dst-take-due");
    let mut schedules = Schedules::load(&dir);

    let fall_day = civil_day(2026, 11, 1);
    let first_0130_ms = ((fall_day * 86_400 + 5 * 3_600 + 1_800) as u64) * 1000;
    let second_0130_ms = ((fall_day * 86_400 + 6 * 3_600 + 1_800) as u64) * 1000;

    let entry = schedules
        .add(
            make_run(&dir),
            "01:30".into(),
            true,
            None,
            &known(&dir),
            first_0130_ms - 60_000,
            &ny_2026_offset,
        )
        .unwrap();
    assert_eq!(entry.next_ms, first_0130_ms);

    // Fires once at first 01:30 EDT.
    let due1 = schedules.take_due(first_0130_ms, &ny_2026_offset);
    assert_eq!(due1.len(), 1);
    // Does NOT fire again at second 01:30 EST!
    let due2 = schedules.take_due(second_0130_ms, &ny_2026_offset);
    assert!(
        due2.is_empty(),
        "must never double-fire on fall-back overlap"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
