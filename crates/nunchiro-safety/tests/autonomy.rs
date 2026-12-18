//! Which action runs without a card in each profile.
use nunchiro_safety::{
    AutonomyFacts, HandsControlFacts, HandsScope, HandsVerbKind, PaymentEvidence, ScopeRead,
    hands_budget, may_remember,
};
use nunchiro_vocab::HandsProfile::{Careful, Smooth, TrustedApp};

fn button(label: &str) -> HandsControlFacts<'_> {
    HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        label,
        identifier: "the-button",
        scope: HandsScope::complete(),
        ..Default::default()
    }
}

fn trusted() -> AutonomyFacts {
    AutonomyFacts {
        stored: TrustedApp,
        ..Default::default()
    }
}

#[test]
fn budgets_are_the_owners_numbers() {
    let of = |p| {
        let b = hands_budget(p);
        (b.lease_ms.map(|ms| ms / 60_000), b.ops, b.idle_ms / 60_000)
    };
    assert_eq!(of(Careful), (Some(60), 150, 10));
    assert_eq!(of(Smooth), (Some(120), 300, 15));
    assert_eq!(of(TrustedApp), (None, 500, 30));
}

#[test]
fn only_trusted_app_runs_a_local_change_unasked() {
    for (stored, runs) in [(Careful, false), (Smooth, false), (TrustedApp, true)] {
        let a = AutonomyFacts {
            stored,
            ..Default::default()
        };
        assert_eq!(a.runs_unasked(&button("Save"), false), runs, "{stored:?}");
    }
    for label in ["Send", "Delete", "OK", "Apply", "Done", "Pay $5", "Zorble"] {
        assert!(!trusted().runs_unasked(&button(label), false), "{label}");
    }
    let mut unread = button("Save");
    unread.scope.read = ScopeRead::Partial;
    assert!(
        !trusted().runs_unasked(&unread, true),
        "not read to the end"
    );
}

#[test]
fn a_trusted_app_asks_where_a_popover_or_the_default_button_means_more() {
    type Spoil = fn(&mut HandsScope<'_>);
    let spoils: [(&str, Spoil); 3] = [
        ("popover", |s| s.role = "AXPopover"),
        ("beside Send", |s| s.has_outward_default = true),
        ("beside Delete", |s| s.has_destructive_default = true),
    ];
    for (what, spoil) in spoils {
        for verb in [HandsVerbKind::Press, HandsVerbKind::Menu] {
            let mut f = button("Save");
            f.verb = verb;
            assert!(trusted().runs_unasked(&f, false), "{verb:?}");
            spoil(&mut f.scope);
            for remembered in [false, true] {
                assert!(!trusted().runs_unasked(&f, remembered), "{what}, {verb:?}");
            }
        }
    }
}

#[test]
fn web_outside_words_and_the_breaker_cap_a_trusted_app() {
    type Cap = fn(&mut AutonomyFacts);
    let caps: [(Cap, _); 5] = [
        (|a| a.web_app = true, Smooth),
        (|a| a.web_target = true, Smooth),
        (|a| a.auto_lease = true, Smooth),
        (|a| a.outside_web = true, Smooth),
        (|a| a.tripped = true, Careful),
    ];
    for (cap, want) in caps {
        let mut a = trusted();
        cap(&mut a);
        assert_eq!(a.effective(), want);
        assert!(!a.runs_unasked(&button("Save"), false), "{a:?}");
    }
    let careful = AutonomyFacts {
        auto_lease: true,
        ..Default::default()
    };
    assert_eq!(careful.effective(), Careful, "a cap never raises");
}

#[test]
fn a_remembered_button_runs_in_every_profile_until_outside_words_arrive() {
    let a = AutonomyFacts::default();
    assert!(a.runs_unasked(&button("Zorble"), true));
    assert!(a.runs_unasked(&button("Save"), true));
    for paused in [
        AutonomyFacts {
            outside_web: true,
            ..a
        },
        AutonomyFacts { tripped: true, ..a },
    ] {
        assert!(!paused.runs_unasked(&button("Zorble"), true), "{paused:?}");
    }
}

#[test]
fn what_may_never_be_remembered() {
    assert!(may_remember(&button("Zorble"), false));
    for label in ["Send", "Delete", "Pay $5", "Order", ""] {
        assert!(!may_remember(&button(label), false), "{label}");
    }
    type Spoil = fn(&mut HandsControlFacts<'_>);
    let spoils: [(&str, Spoil); 13] = [
        ("default button", |f| f.is_default_button = true),
        ("sheet", |f| f.scope.role = "AXSheet"),
        ("popover", |f| f.scope.role = "AXPopover"),
        ("the window sends by default", |f| {
            f.scope.has_outward_default = true
        }),
        ("the window deletes by default", |f| {
            f.scope.has_destructive_default = true
        }),
        ("nothing names it but its word", |f| f.identifier = ""),
        ("web page", |f| f.scope.in_web_content = true),
        ("password field", |f| f.scope.secure_field = true),
        ("half read", |f| f.scope.rest_read = ScopeRead::Partial),
        ("amount", |f| f.scope.payment.amount = true),
        ("card code elsewhere", |f| {
            f.scope.rest_payment.card_code = true
        }),
        ("payment form", |f| {
            f.scope.payment = PaymentEvidence {
                card_number: true,
                ..Default::default()
            }
        }),
        ("typed text", |f| f.verb = HandsVerbKind::SetValue),
    ];
    for (what, spoil) in spoils {
        let mut f = button("Zorble");
        spoil(&mut f);
        assert!(!may_remember(&f, false), "{what}");
        assert!(
            !AutonomyFacts::default().runs_unasked(&f, true) || what == "typed text",
            "{what}"
        );
    }
}

#[test]
fn a_remembered_button_never_runs_in_a_web_based_app() {
    let web = AutonomyFacts {
        web_app: true,
        ..AutonomyFacts::default()
    };
    assert!(!web.runs_unasked(&button("Zorble"), true));
    assert!(!may_remember(&button("Zorble"), true));
}

#[test]
fn an_identifier_of_the_window_or_a_word_the_kernel_knows_names_a_button_too() {
    let mut plain = button("Zorble");
    plain.identifier = "";
    assert!(!may_remember(&plain, false));
    plain.scope.container_identified = true;
    assert!(may_remember(&plain, false));
    let mut save = button("Save");
    save.identifier = "";
    assert!(may_remember(&save, false));
}
