use nunchiro_safety::authority::{
    Allow, Authority, AuthorityShort, MachineAccess, Need, Reach, Web, meet,
};
use nunchiro_vocab::{NativeMcp, PermissionChoice};
use std::collections::BTreeSet;

fn names(list: &[&str]) -> Allow<String> {
    Allow::only(list.iter().map(|s| s.to_string()))
}

fn set(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|s| s.to_string()).collect()
}

/// A spread of authorities: the top, read-only slots, private and sealed reaches, both machine ends, and every kind
/// of allow list.
fn samples() -> Vec<Authority> {
    let top = Authority::top();
    vec![
        top.clone(),
        Authority {
            write: false,
            permission: PermissionChoice::Ask,
            mcp: names(&["docs"]),
            ..top.clone()
        },
        Authority {
            permission: PermissionChoice::Auto,
            reach: Reach {
                private: false,
                web: Web::Sealed,
                hands: false,
            },
            machine: Some(MachineAccess::Auto),
            skills: names(&["review", "rust"]),
            ..top.clone()
        },
        Authority {
            write: true,
            permission: PermissionChoice::AcceptEdits,
            reach: Reach {
                private: true,
                web: Web::Named([7; 8]),
                hands: true,
            },
            machine: Some(MachineAccess::ApprovalRequired),
            mcp: names(&["docs", "mail"]),
            native_mcp: NativeMcp::Off,
            skills: names(&["rust"]),
            folders: names(&["/work/app"]),
        },
        Authority {
            permission: PermissionChoice::Own,
            reach: Reach {
                private: true,
                web: Web::None,
                hands: false,
            },
            mcp: Allow::none(),
            folders: names(&["/work/app", "/work/lib"]),
            ..top
        },
    ]
}

fn no_need() -> Need {
    Need::default()
}

#[test]
fn meet_is_monotonic_idempotent_commutative_and_enforces_no_laundering() {
    let all = samples();
    for slot in &all {
        for place in &all {
            for parent in &all {
                let m = meet(slot, place, parent, None, None, &[], &no_need()).unwrap();
                // Monotonic: never above any input.
                for input in [slot, place, parent] {
                    assert!(m.le(input), "{m:?} is above {input:?}");
                }
                // Commutative: the order of the inputs never changes the result.
                assert_eq!(
                    m,
                    meet(parent, slot, place, None, None, &[], &no_need()).unwrap()
                );
                assert_eq!(
                    m,
                    meet(place, parent, slot, None, None, &[], &no_need()).unwrap()
                );
                // Idempotent: a result met with itself is itself.
                assert_eq!(m, meet(&m, &m, &m, None, None, &[], &no_need()).unwrap());
                // The optional inputs are ceilings too: a bot, a prior seat and a skill only lower.
                for extra in &all {
                    let with_bot =
                        meet(slot, place, parent, Some(extra), None, &[], &no_need()).unwrap();
                    assert!(with_bot.le(&m) && with_bot.le(extra));
                    let as_prior =
                        meet(slot, place, parent, None, Some(extra), &[], &no_need()).unwrap();
                    let as_skill = meet(
                        slot,
                        place,
                        parent,
                        None,
                        None,
                        std::slice::from_ref(extra),
                        &no_need(),
                    )
                    .unwrap();
                    assert_eq!(with_bot, as_prior);
                    assert_eq!(with_bot, as_skill);
                }
            }
        }
    }

    // No laundering: a private input never leaves the sealed open-web store, also when the seat itself is not
    // private and every other input asks for the sealed store.
    let sealed = Authority {
        reach: Reach {
            private: false,
            web: Web::Sealed,
            hands: false,
        },
        ..Authority::top()
    };
    let private_sealed = Authority {
        reach: Reach {
            private: true,
            web: Web::Sealed,
            hands: false,
        },
        ..Authority::top()
    };
    let clean = meet(&sealed, &sealed, &sealed, None, None, &[], &no_need()).unwrap();
    assert_eq!(clean.reach.web, Web::Sealed);
    assert_eq!(sealed.reach.meet(Reach::TOP), sealed.reach);
    assert_eq!(Reach::TOP.meet(sealed.reach), sealed.reach);
    assert_eq!(private_sealed.reach.meet(Reach::TOP).web, Web::None);
    for (bot, prior) in [(Some(&private_sealed), None), (None, Some(&private_sealed))] {
        let m = meet(&sealed, &sealed, &sealed, bot, prior, &[], &no_need()).unwrap();
        assert!(!m.reach.private);
        assert_eq!(m.reach.web, Web::None, "a private input kept the open web");
    }
    let m = meet(
        &sealed,
        &sealed,
        &private_sealed,
        None,
        None,
        &[],
        &no_need(),
    )
    .unwrap();
    assert_eq!(m.reach.web, Web::None);
}

#[test]
fn a_bot_can_lower_a_seat_and_never_raise_it() {
    let reader = Authority {
        reach: Reach::default(),
        write: false,
        permission: PermissionChoice::Ask,
        mcp: names(&["docs"]),
        skills: names(&["review"]),
        ..Authority::top()
    };
    let strong_bot = Authority {
        reach: Reach {
            private: true,
            web: Web::Named([1; 8]),
            hands: true,
        },
        mcp: names(&["docs", "mail", "bank"]),
        ..Authority::top()
    };
    let m = meet(
        &reader,
        &Authority::top(),
        &Authority::top(),
        Some(&strong_bot),
        None,
        &[],
        &no_need(),
    )
    .unwrap();
    assert!(!m.write);
    assert_eq!(m.permission, PermissionChoice::Ask);
    assert_eq!(m.mcp, names(&["docs"]));
    assert_eq!(m.skills, names(&["review"]));
    assert_eq!(
        m.reach,
        Reach::default(),
        "the bot's reach reached the seat"
    );
    assert_eq!(m.native_mcp, NativeMcp::Inherit);
}

#[test]
fn an_unmet_need_is_a_refusal_naming_each_short_part() {
    let reader = Authority {
        write: false,
        mcp: names(&["docs"]),
        skills: names(&["review"]),
        ..Authority::top()
    };
    let top = Authority::top();
    let need = Need {
        write: true,
        mcp: set(&["docs", "mail"]),
        skills: set(&["review", "rust"]),
    };
    assert_eq!(
        meet(&reader, &top, &top, None, None, &[], &need),
        Err(AuthorityShort {
            missing: vec!["write", "mcp", "skills"]
        })
    );
    let met = Need {
        write: false,
        mcp: set(&["docs"]),
        skills: set(&["review"]),
    };
    assert!(meet(&reader, &top, &top, None, None, &[], &met).is_ok());
    // `Any` allows every needed name.
    assert!(meet(&top, &top, &top, None, None, &[], &need).is_ok());
}

/// Every field of an authority and of a need is a closed value or a set of names. This destructuring names each
/// field, so a new field (a place where free text such as a bot's memory or its own description could enter) does
/// not compile until this proof is read again.
#[test]
fn no_memory_or_soul_text_is_an_input() {
    let Authority {
        write,
        permission,
        reach,
        machine,
        mcp,
        native_mcp,
        skills,
        folders,
    } = Authority::top();
    let _: (bool, PermissionChoice, Reach, Option<MachineAccess>) =
        (write, permission, reach, machine);
    let _: (Allow<String>, NativeMcp, Allow<String>, Allow<String>) =
        (mcp, native_mcp, skills, folders);
    let Need { write, mcp, skills } = Need::default();
    let _: (bool, BTreeSet<String>, BTreeSet<String>) = (write, mcp, skills);

    // A name is only ever matched, never read: a result holds no name that some input did not allow.
    let a = Authority {
        skills: names(&["soul", "memory", "review"]),
        ..Authority::top()
    };
    let b = Authority {
        skills: names(&["review"]),
        ..Authority::top()
    };
    let m = meet(&a, &b, &Authority::top(), None, None, &[], &Need::default()).unwrap();
    assert_eq!(m.skills, names(&["review"]));
}

#[test]
fn lint_probe() {
    let bytes: Vec<u8> = Vec::new();
    assert!(bytes.len() == 0);
}
