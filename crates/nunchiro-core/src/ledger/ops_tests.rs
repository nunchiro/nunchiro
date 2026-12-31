use super::*;
use crate::ledger::review::policy_worktree;

#[test]
fn auto_small_change_merges_with_a_core_receipt_and_no_reviewer() {
    policy_worktree("auto", |home, ledger, task| {
        assert!(
            policy_request(home, task, "merge")
                .unwrap_err()
                .contains("task prove")
        );
        policy_request(home, task, "prove").unwrap();
        assert!(matches!(
            policy_request(home, task, "merge").unwrap(),
            crate::api::Reply::Text { .. }
        ));
        let granted = ledger.list().unwrap().remove(0);
        assert!(granted.review.is_none());
        assert_eq!(granted.merge.unwrap().revision, revision_of(task).unwrap());
        policy_done(ledger, task, &|_| Ok(Default::default())).unwrap();
    });
}

#[test]
fn auto_refuses_a_seat_typed_receipt() {
    policy_worktree("auto", |home, ledger, task| {
        let pin = revision_of(task).unwrap();
        for (by, sha, command) in [
            (ReceiptBy::Seat, pin.as_str(), "test -d ."),
            (ReceiptBy::Core, "stale", "test -d ."),
            (ReceiptBy::Core, pin.as_str(), "true"),
        ] {
            ledger
                .change_task_with_wakes(&task.id, |t, _| {
                    t.receipt = Some(ItemReceipt::new(sha, command, "pass", by));
                    Ok(true)
                })
                .unwrap();
            assert!(
                policy_request(home, task, "merge")
                    .unwrap_err()
                    .contains("task prove")
            );
            assert!(
                policy_done(ledger, task, &|_| Ok(Default::default()))
                    .unwrap_err()
                    .starts_with("proof_required")
            );
        }
    });
}

#[test]
fn manual_non_protected_forces_owner_card_saying_not_reviewed() {
    policy_worktree("manual", |home, ledger, task| {
        assert!(matches!(
            policy_request(home, task, "merge").unwrap(),
            crate::api::Reply::Tasks { .. }
        ));
        let cards = crate::queue::Queue::open(home).unwrap().owner_items();
        assert!(cards.iter().any(|card| matches!(
            &card.owner,
            Some(crate::queue::OwnerAsk::Merge { title, reason, .. })
                if reason.as_deref() == Some("manual") && title.contains("Not reviewed. Not verified.")
        )));
        assert!(ledger.list().unwrap()[0].merge.is_none());
    });
}

#[test]
fn a_protected_path_needs_a_reviewer_in_manual() {
    policy_worktree("manual", |home, ledger, task| {
        ledger
            .set_rule(&task.place, |p| {
                p.review_paths.push("code".into());
                Ok(())
            })
            .unwrap();
        assert!(
            policy_request(home, task, "merge")
                .unwrap_err()
                .contains("required review path")
        );
        assert!(ledger.list().unwrap()[0].protected_seen.is_some());
    });
}

#[test]
fn close_snapshot_refuses_if_way_changes_during_probe() {
    policy_worktree("manual", |_, ledger, task| {
        let err = policy_done(ledger, task, &|_| {
            ledger.set_place(&task.place, Some("always"), None, None)?;
            Ok(Default::default())
        })
        .unwrap_err();
        assert!(err.starts_with("item_changed"));
        assert!(policy_done(ledger, task, &|_| Ok(Default::default())).is_err());
    });
}

#[test]
fn protected_seen_blocks_post_merge_empty_diff_bypass() {
    policy_worktree("manual", |home, ledger, task| {
        ledger
            .set_rule(&task.place, |p| {
                p.review_paths.push("code".into());
                Ok(())
            })
            .unwrap();
        let done = || policy_done(ledger, task, &|_| Ok(Default::default()));
        assert!(done().unwrap_err().contains("required review path"));
        let pin = revision_of(task).unwrap();
        policy_git(&task.place, &["merge", "--ff-only", &pin]);
        assert_eq!(changed(task, Some(&pin)).lines(), Some(0));
        assert!(done().unwrap_err().contains("required review path"));
        assert!(
            policy_request(home, task, "merge")
                .unwrap_err()
                .contains("required review path")
        );
        let reviewed = ledger
            .fixture_review(
                &task.id,
                Review {
                    revision: pin,
                    pass: true,
                    lead: false,
                    name: "Reviewer".into(),
                    by: "reviewer".into(),
                    at: 4,
                    note: String::new(),
                },
            )
            .unwrap();
        assert!(reviewed.protected_seen.is_none());
        done().unwrap();
    });
}
