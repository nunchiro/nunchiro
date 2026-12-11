//! Acceptance tests for the Reach lattice in Caps (R1–R4, legal default, `life.reach` flag, in-session clamps, and
//! backward compatibility).
use super::*;
use crate::api::{AgentKind, LifetimePatch, PermissionChoice, Request, StartSession};
use crate::ledger::{Place, Seat};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;

fn scratch(name: &str) -> std::path::PathBuf {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-reach-{name}-{}",
        crate::store::new_id().unwrap()
    ));
    fs::create_dir_all(&home).unwrap();
    fs::canonicalize(home).unwrap()
}

fn auto_place() -> Place {
    Place {
        seats: "auto".into(),
        ..Place::default()
    }
}

#[test]
fn caps_is_copy_and_profile_key_is_deterministic() {
    fn assert_copy<T: Copy>() {}
    assert_copy::<ProfileKey>();
    assert_copy::<WebReach>();
    assert_copy::<Reach>();
    assert_copy::<Caps>();

    let a1 = ProfileKey::from_id("errand-bot");
    let a2 = ProfileKey::from_id("errand-bot");
    let b = ProfileKey::from_id("other-bot");
    assert_eq!(a1, a2);
    assert_ne!(a1, b);
    assert_ne!(a1, ProfileKey::default());
}

/// R1 (No Lethal Trifecta): `private && web == WebReach::Sealed` is refused with `reach_conflict`.
#[test]
fn private_and_sealed_is_refused() {
    let ask_explicit = CapsAsk {
        reach: Some(ReachAsk {
            private: Some(true),
            web: Some(WebReach::Sealed),
            hands: Some(false),
            binding: None,
            owner_mcp: Some(true),
        }),
        reach_ceiling: ReachCeiling::home(),
        ..CapsAsk::new(AgentKind::Claude)
    };
    let err = clamp(
        &Caps::owner(),
        &auto_place(),
        &Limits::default(),
        &ask_explicit,
    )
    .expect_err("private + sealed must be refused");
    assert_eq!(err.code(), "reach_conflict", "{err}");
    assert!(err.to_string().starts_with("reach_conflict:"), "{err}");

    // Derived private (owner_mcp = true in Home) + explicit Sealed is also refused with `reach_conflict`.
    let ask_derived = CapsAsk {
        owner_mcp: Some(true),
        reach: Some(ReachAsk {
            private: None,
            web: Some(WebReach::Sealed),
            hands: None,
            binding: None,
            owner_mcp: None,
        }),
        reach_ceiling: ReachCeiling::home(),
        ..CapsAsk::new(AgentKind::Claude)
    };
    let err = clamp(
        &Caps::owner(),
        &auto_place(),
        &Limits::default(),
        &ask_derived,
    )
    .expect_err("derived private + explicit sealed must be refused");
    assert_eq!(err.code(), "reach_conflict", "{err}");

    // Even in a project place, an explicit private + Sealed ask returns `reach_conflict`.
    let ask_proj = CapsAsk {
        reach: Some(ReachAsk {
            private: Some(true),
            web: Some(WebReach::Sealed),
            ..ReachAsk::default()
        }),
        reach_ceiling: ReachCeiling::default(),
        ..CapsAsk::new(AgentKind::Claude)
    };
    let err = clamp(&Caps::owner(), &auto_place(), &Limits::default(), &ask_proj)
        .expect_err("explicit private + sealed in project must be refused");
    assert_eq!(err.code(), "reach_conflict", "{err}");
}

/// R3 (No Laundering): a parent with `private == true` never starts a `WebReach::Sealed` child, even when
/// `child.private == false`.
#[test]
fn private_parent_gets_no_sealed_child() {
    let k = ProfileKey::from_id("shop");
    for parent_web in [WebReach::None, WebReach::Named(k)] {
        let parent = Caps {
            depth: 1,
            reach: Reach {
                private: true,
                web: parent_web,
                hands: false,
            },
            ..Caps::owner()
        };
        let child_ask = CapsAsk {
            owner_mcp: Some(false),
            reach: Some(ReachAsk {
                private: Some(false),
                web: Some(WebReach::Sealed),
                hands: Some(false),
                binding: None,
                owner_mcp: Some(false),
            }),
            reach_ceiling: ReachCeiling::home(),
            ..CapsAsk::new(AgentKind::Claude)
        };
        let err = clamp(&parent, &auto_place(), &Limits::default(), &child_ask)
            .expect_err("private parent must never spawn a sealed child");
        assert_eq!(err.code(), "reach_conflict", "{parent_web:?}: {err}");

        // Derived web for a non-private child of a private parent never falls back to Sealed.
        let derived_ask = CapsAsk {
            owner_mcp: Some(false),
            reach: Some(ReachAsk {
                private: Some(false),
                web: None,
                hands: None,
                binding: None,
                owner_mcp: Some(false),
            }),
            reach_ceiling: ReachCeiling::home(),
            ..CapsAsk::new(AgentKind::Claude)
        };
        let child = clamp(&parent, &auto_place(), &Limits::default(), &derived_ask)
            .expect("derived child of private parent should succeed with non-sealed web");
        assert_ne!(child.reach.web, WebReach::Sealed);
        assert_eq!(child.reach.web, parent_web);
    }
}

/// R2 (Child <= Parent): exhaustive lattice monotonicity over all legal parent and child Reach states.
#[test]
fn child_reach_never_exceeds_parent() {
    let k1 = ProfileKey::from_id("profile-a");
    let k2 = ProfileKey::from_id("profile-b");
    let webs = [
        WebReach::None,
        WebReach::Sealed,
        WebReach::Named(k1),
        WebReach::Named(k2),
    ];
    let all_allowed = ReachCeiling {
        is_home: true,
        allow_private: true,
        allow_named_web: true,
        allow_hands: true,
    };

    for p_priv in [false, true] {
        for p_hands in [false, true] {
            for p_web in [WebReach::None, WebReach::Sealed, WebReach::Named(k1)] {
                if p_priv && p_web == WebReach::Sealed {
                    continue;
                }
                let parent_reach = Reach {
                    private: p_priv,
                    web: p_web,
                    hands: p_hands,
                };
                let parent = Caps {
                    depth: 1,
                    owner_mcp: p_priv,
                    reach: parent_reach,
                    ..Caps::owner()
                };
                for c_priv in [false, true] {
                    for c_hands in [false, true] {
                        for c_web in webs {
                            let child_reach = Reach {
                                private: c_priv,
                                web: c_web,
                                hands: c_hands,
                            };
                            let ask = CapsAsk {
                                owner_mcp: Some(c_priv && p_priv),
                                reach: Some(ReachAsk::exact(child_reach)),
                                reach_ceiling: all_allowed,
                                ..CapsAsk::new(AgentKind::Claude)
                            };
                            let res = clamp(&parent, &auto_place(), &Limits::default(), &ask);
                            let legal = reach_le(child_reach, parent_reach)
                                && !(c_priv && c_web == WebReach::Sealed)
                                && !(p_priv && c_web == WebReach::Sealed);
                            match res {
                                Ok(got) => {
                                    assert!(
                                        legal,
                                        "illegal child {child_reach:?} granted under {parent_reach:?}"
                                    );
                                    assert_eq!(got.reach, child_reach);
                                    assert!(reach_le(got.reach, parent_reach));
                                }
                                Err(err) => {
                                    assert!(
                                        !legal,
                                        "legal child {child_reach:?} refused under {parent_reach:?}: {err}"
                                    );
                                    if (c_priv && c_web == WebReach::Sealed)
                                        || (p_priv && c_web == WebReach::Sealed)
                                    {
                                        assert_eq!(err.code(), "reach_conflict", "{err}");
                                    } else {
                                        assert_eq!(err.code(), "caps_escalation_denied", "{err}");
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// R4 (Place Ceiling): project seats without explicit rules have `private = false`, `hands = false`, and cannot get
/// `Named(_)` or `private` or `hands`.
#[test]
fn project_seat_has_no_private_reach() {
    let project_ceiling = ReachCeiling::default();
    let k = ProfileKey::from_id("work");

    // Derived project seat without owner MCP has private = false, hands = false, web = Sealed.
    let derived = CapsAsk {
        owner_mcp: Some(false),
        reach: Some(ReachAsk::default()),
        reach_ceiling: project_ceiling,
        ..CapsAsk::new(AgentKind::Claude)
    };
    let got = clamp(&Caps::owner(), &auto_place(), &Limits::default(), &derived).unwrap();
    assert!(!got.reach.private);
    assert!(!got.reach.hands);
    assert_eq!(got.reach.web, WebReach::Sealed);

    // Truthful derivation: a project seat with live owner MCP stays private with web = None (never Sealed).
    let with_mcp = CapsAsk {
        owner_mcp: Some(true),
        reach: Some(ReachAsk::default()),
        reach_ceiling: project_ceiling,
        ..CapsAsk::new(AgentKind::Claude)
    };
    let got_mcp = clamp(&Caps::owner(), &auto_place(), &Limits::default(), &with_mcp).unwrap();
    assert!(got_mcp.reach.private);
    assert!(!got_mcp.reach.hands);
    assert_eq!(got_mcp.reach.web, WebReach::None);

    // Explicit asks for private, Named(k), or hands in a project place without rules are refused.
    for (label, reach_ask) in [
        (
            "private",
            ReachAsk {
                private: Some(true),
                web: Some(WebReach::None),
                ..ReachAsk::default()
            },
        ),
        (
            "named_web",
            ReachAsk {
                private: Some(false),
                web: Some(WebReach::Named(k)),
                ..ReachAsk::default()
            },
        ),
        (
            "hands",
            ReachAsk {
                private: Some(false),
                web: Some(WebReach::None),
                hands: Some(true),
                ..ReachAsk::default()
            },
        ),
    ] {
        let ask = CapsAsk {
            reach: Some(reach_ask),
            reach_ceiling: project_ceiling,
            ..CapsAsk::new(AgentKind::Claude)
        };
        let err = clamp(&Caps::owner(), &auto_place(), &Limits::default(), &ask)
            .expect_err(&format!("{label} must be refused in project place"));
        assert_eq!(err.code(), "caps_escalation_denied", "{label}: {err}");
    }

    // Even in Home, `hands` requires an explicit per-bot owner rule.
    let home_hands = CapsAsk {
        reach: Some(ReachAsk {
            private: Some(true),
            web: Some(WebReach::None),
            hands: Some(true),
            ..ReachAsk::default()
        }),
        reach_ceiling: ReachCeiling::home(),
        ..CapsAsk::new(AgentKind::Claude)
    };
    let err = clamp(
        &Caps::owner(),
        &auto_place(),
        &Limits::default(),
        &home_hands,
    )
    .expect_err("hands without per-bot rule must be refused in Home");
    assert_eq!(err.code(), "caps_escalation_denied", "{err}");

    // With explicit rules, project private/named and per-bot hands are permitted.
    let explicit_project = ReachCeiling {
        is_home: false,
        allow_private: true,
        allow_named_web: true,
        allow_hands: true,
    };
    let ok_ask = CapsAsk {
        reach: Some(ReachAsk {
            private: Some(true),
            web: Some(WebReach::Named(k)),
            hands: Some(true),
            ..ReachAsk::default()
        }),
        reach_ceiling: explicit_project,
        ..CapsAsk::new(AgentKind::Claude)
    };
    let got = clamp(&Caps::owner(), &auto_place(), &Limits::default(), &ok_ask).unwrap();
    assert_eq!(
        got.reach,
        Reach {
            private: true,
            web: WebReach::Named(k),
            hands: true,
        }
    );
}

/// Backward compatibility: with `life.reach` off (explicit rollback), seats without `reach` read as `Reach::default()` and
/// behave identically to today (browser verbs are not blocked by Reach).
#[test]
fn old_seat_without_reach_reads_as_today() {
    let empty_features = BTreeMap::new();
    assert!(!reach_enabled(&empty_features));
    let off_features: BTreeMap<String, serde_json::Value> =
        [(REACH_KEY.to_string(), json!("off"))].into();
    assert!(!reach_enabled(&off_features));

    let legacy_seat_json = r#"{
        "session": "s-legacy",
        "name": "Builder",
        "role": "builder",
        "writes": true,
        "at": 100
    }"#;
    let seat: Seat = serde_json::from_str(legacy_seat_json).unwrap();
    let caps = of_seat(&seat, &auto_place());
    assert_eq!(caps.reach, Reach::default());

    // When life.reach == "off", browser::check_reach does not block even when reach.web == None.
    assert!(crate::browser::check_reach(false, caps.reach).is_ok());
}

/// Legal default: a private seat with no Named binding derives `web = WebReach::None` (start is not bricked), and
/// browser verbs return `reach_denied` when `life.reach == "on"`.
#[test]
fn legal_default_private_without_binding_gets_web_none_and_browser_returns_reach_denied() {
    let ask = CapsAsk {
        owner_mcp: Some(true),
        reach: Some(ReachAsk {
            private: None,
            web: None,
            hands: None,
            binding: None,
            owner_mcp: Some(true),
        }),
        reach_ceiling: ReachCeiling::home(),
        ..CapsAsk::new(AgentKind::Claude)
    };
    let got = clamp(&Caps::owner(), &auto_place(), &Limits::default(), &ask)
        .expect("private seat with no binding must not brick start");
    assert!(got.reach.private);
    assert_eq!(got.reach.web, WebReach::None);
    assert!(!got.reach.hands);

    let err = crate::browser::check_reach(true, got.reach)
        .expect_err("browser verb must be refused when life.reach is on and web == None");
    assert!(err.starts_with("reach_denied:"), "{err}");

    // With a Named binding in Home, the private seat gets WebReach::Named and browser verbs are allowed.
    let k = ProfileKey::from_id("errand");
    let bound_ask = CapsAsk {
        owner_mcp: Some(true),
        reach: Some(ReachAsk {
            binding: Some(k),
            owner_mcp: Some(true),
            ..ReachAsk::default()
        }),
        reach_ceiling: ReachCeiling::home(),
        ..CapsAsk::new(AgentKind::Claude)
    };
    let bound = clamp(
        &Caps::owner(),
        &auto_place(),
        &Limits::default(),
        &bound_ask,
    )
    .unwrap();
    assert_eq!(
        bound.reach,
        Reach {
            private: true,
            web: WebReach::Named(k),
            hands: false,
        }
    );
    assert!(crate::browser::check_reach(true, bound.reach).is_ok());

    // Non-private seat with no binding gets Sealed web and browser verbs are allowed.
    let non_private_ask = CapsAsk {
        owner_mcp: Some(false),
        reach: Some(ReachAsk {
            owner_mcp: Some(false),
            ..ReachAsk::default()
        }),
        reach_ceiling: ReachCeiling::default(),
        ..CapsAsk::new(AgentKind::Claude)
    };
    let open = clamp(
        &Caps::owner(),
        &auto_place(),
        &Limits::default(),
        &non_private_ask,
    )
    .unwrap();
    assert_eq!(
        open.reach,
        Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        }
    );
    assert!(crate::browser::check_reach(true, open.reach).is_ok());
}

/// Start-path reach derivation (`Sessions::derive_start_reach`) and `browser::serve` enforcement under `life.reach`.
#[test]
fn start_path_derivation_and_browser_serve_enforce_reach() {
    let home = scratch("start-path");
    let proj = scratch("start-proj");
    fs::create_dir_all(crate::team::Team::open(&home).home()).unwrap();
    let home_dir = crate::team::Team::open(&home).home();
    crate::extensions::mcp_add_scoped(&home, "home-mail", &["/bin/true".into()], None, true)
        .unwrap();
    let fake_user = scratch("start-user");
    fs::write(
        fake_user.join(".claude.json"),
        r#"{"claudeAiMcpEverConnected":["claude.ai Gmail"]}"#,
    )
    .unwrap();
    let mut core = crate::sessions::Sessions::open(&home)
        .unwrap()
        .with_user_home(&fake_user);

    let mk_start = |dir: &std::path::Path| StartSession {
        account: None,
        kind: AgentKind::Claude,
        project: dir.to_path_buf(),
        worktree: false,
        label: "test".into(),
        args: vec![],
        model: None,
        effort: None,
        resume: None,
    };

    // Explicit rollback ("off"): start path derives None and browser::serve does not refuse with reach_denied.
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some([(REACH_KEY.to_string(), json!("off"))].into()),
            ..Default::default()
        },
    })
    .unwrap();
    let mut launch = core.launch(mk_start(&proj));
    launch.cwd = proj.clone();
    assert_eq!(core.derive_start_reach(&launch, None).unwrap(), None);
    let req = Request::Browser {
        verb: crate::browser::Verb::Tabs {},
        note: None,
    };
    let off_err = crate::browser::serve(&home, false, &req, || Ok("s-private".into()))
        .unwrap()
        .unwrap_err();
    assert!(!off_err.starts_with("reach_denied:"), "{off_err}");

    // Turn life.reach on.
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some([(REACH_KEY.to_string(), json!("on"))].into()),
            ..Default::default()
        },
    })
    .unwrap();

    // Project seat with no_mcp derives private=false, web=Sealed, hands=false.
    let mut no_mcp_launch = core.launch(mk_start(&proj));
    no_mcp_launch.cwd = proj.clone();
    no_mcp_launch.set_test_no_mcp(true);
    let proj_reach = core
        .derive_start_reach(&no_mcp_launch, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        proj_reach,
        Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        }
    );

    // Project seat that still mounts owner MCP truthfully derives private=true, web=None (never Sealed).
    let proj_mcp_reach = core.derive_start_reach(&launch, None).unwrap().unwrap();
    assert_eq!(
        proj_mcp_reach,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }
    );

    // Home seat without binding derives private=true, web=None, hands=false (legal default).
    let mut home_launch = core.launch(mk_start(&home_dir));
    home_launch.set_test_id("home-seat-1");
    home_launch.cwd = home_dir.clone();
    let home_reach = core
        .derive_start_reach(&home_launch, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        home_reach,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }
    );

    // browser::serve refuses a web=None seat with `reach_denied:` when life.reach is on.
    let err = crate::browser::serve(&home, false, &req, || Ok("s-private".into()))
        .unwrap()
        .unwrap_err();
    assert!(err.starts_with("reach_denied:"), "{err}");

    // Global browser.profiles.default does NOT grant Named web to a private Home seat.
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some(
                [(
                    "browser.profiles".to_string(),
                    json!({"default": "errand", "list": [{"id": "errand", "name": "Errand"}]}),
                )]
                .into(),
            ),
            ..Default::default()
        },
    })
    .unwrap();
    let unbound_home = core
        .derive_start_reach(&home_launch, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        unbound_home,
        Reach {
            private: true,
            web: WebReach::None,
            hands: false,
        }
    );

    // Explicit space binding grants WebReach::Named(k) to the private Home seat.
    core.handle(Request::QuitSettings {
        patch: LifetimePatch {
            features: Some(
                [(
                    "browser.space_profiles".to_string(),
                    json!([["home-seat-1", "errand"]]),
                )]
                .into(),
            ),
            ..Default::default()
        },
    })
    .unwrap();
    let bound_reach = core
        .derive_start_reach(&home_launch, None)
        .unwrap()
        .unwrap();
    assert_eq!(
        bound_reach,
        Reach {
            private: true,
            web: WebReach::Named(ProfileKey::from_id("errand")),
            hands: false,
        }
    );
}

/// `life.reach` is a window-only feature flag (`"off"` | `"on"`, default `"on"`): invalid values, session writes,
/// and remote writes are all refused fail-closed.
#[test]
fn life_reach_setting_is_window_only_and_rejects_invalid_values() {
    let home = scratch("flag");
    let mut core = crate::sessions::Sessions::open(&home).unwrap();
    let patch = |v| LifetimePatch {
        features: Some([(REACH_KEY.to_string(), v)].into()),
        ..Default::default()
    };

    // Default is off.
    assert!(!core.reach_enabled());

    // Invalid values (empty, wrong case, booleans, numbers, objects, arrays, non-ASCII UTF-8, oversized) are rejected.
    let oversized = "x".repeat(5000);
    for bad in [
        json!(""),
        json!("ON"),
        json!("OFF"),
        json!("true"),
        json!("yes"),
        json!("on "),
        json!("on\n"),
        json!("оn"), // Cyrillic 'о'
        json!(true),
        json!(false),
        json!(1),
        json!([]),
        json!({}),
        json!(oversized),
    ] {
        let err = core
            .handle(Request::QuitSettings {
                patch: patch(bad.clone()),
            })
            .expect_err(&format!("invalid life.reach value {bad:?} must be refused"));
        assert!(
            err.contains(REACH_KEY) || err.contains("bytes"),
            "{bad:?}: {err}"
        );
    }
    assert!(
        !core.reach_enabled(),
        "failed saves must keep the flag as it was"
    );

    // Owner save turns it on and off and clears with null.
    core.handle(Request::QuitSettings {
        patch: patch(json!("on")),
    })
    .unwrap();
    assert!(core.reach_enabled());
    core.handle(Request::QuitSettings {
        patch: patch(json!("off")),
    })
    .unwrap();
    assert!(!core.reach_enabled());
    core.handle(Request::QuitSettings {
        patch: patch(json!("on")),
    })
    .unwrap();
    core.handle(Request::QuitSettings {
        patch: patch(serde_json::Value::Null),
    })
    .unwrap();
    assert!(
        !core.reach_enabled(),
        "null clears back to the default, off"
    );

    // Session caller cannot write `life.reach`.
    let session = crate::grants::Caller {
        id: "s-agent".into(),
        project: home.clone(),
    };
    let save_on = Request::QuitSettings {
        patch: patch(json!("on")),
    };
    assert_eq!(
        core.check_agent(&session, &save_on),
        Err("operation not granted".into())
    );
    // Remote machine settings cannot write `life.reach`.
    assert!(crate::machines::settings::check_quit_patch(&patch(json!("on"))).is_err());

    // Only an explicit "on" turns reach on; a damaged value reads as the default, off.
    for damaged in [json!(true), json!(1), json!("invalid"), json!({})] {
        let features = [(REACH_KEY.to_string(), damaged)].into();
        assert!(!reach_enabled(&features));
    }
}

/// In-session mode and argument widening checks cannot escalate Reach.
#[test]
fn in_session_mode_and_widen_cannot_escalate_reach() {
    let k1 = ProfileKey::from_id("one");
    let k2 = ProfileKey::from_id("two");
    let home_all = ReachCeiling {
        is_home: true,
        allow_private: true,
        allow_named_web: true,
        allow_hands: true,
    };

    // Private seat with web=None cannot escalate to Sealed (R3 -> reach_conflict) or Named(k1) or hands=true.
    let priv_none = Reach {
        private: true,
        web: WebReach::None,
        hands: false,
    };
    let err = check_reach_change(
        priv_none,
        Reach {
            private: false,
            web: WebReach::Sealed,
            hands: false,
        },
        home_all,
    )
    .expect_err("private seat must not switch to sealed web in-session");
    assert_eq!(err.code(), "reach_conflict", "{err}");

    let err = check_reach_change(
        priv_none,
        Reach {
            private: true,
            web: WebReach::Named(k1),
            hands: false,
        },
        home_all,
    )
    .expect_err("web=None seat must not gain Named web in-session");
    assert_eq!(err.code(), "caps_escalation_denied", "{err}");

    let err = check_reach_change(
        priv_none,
        Reach {
            private: true,
            web: WebReach::None,
            hands: true,
        },
        home_all,
    )
    .expect_err("hands=false seat must not gain hands in-session");
    assert_eq!(err.code(), "caps_escalation_denied", "{err}");

    // Named(k1) cannot switch to Named(k2) or Sealed; narrowing to None succeeds.
    let named = Reach {
        private: false,
        web: WebReach::Named(k1),
        hands: true,
    };
    assert_eq!(
        check_reach_change(
            named,
            Reach {
                private: false,
                web: WebReach::Named(k2),
                hands: true,
            },
            home_all
        )
        .unwrap_err()
        .code(),
        "caps_escalation_denied"
    );
    assert_eq!(
        check_reach_change(
            named,
            Reach {
                private: false,
                web: WebReach::None,
                hands: false,
            },
            home_all
        )
        .unwrap(),
        Reach::default()
    );

    // Argument widening: non-private / sealed-web seat refuses MCP/settings flags even at FullAccess.
    let sealed = Reach {
        private: false,
        web: WebReach::Sealed,
        hands: false,
    };
    for bad in [
        vec!["--mcp-config".into(), "/tmp/mcp.json".into()],
        vec!["--settings".into(), "/tmp/s.json".into()],
        vec!["--plugin-dir".into(), "/tmp/p".into()],
    ] {
        assert!(
            names_reach_widening(AgentKind::Claude, sealed, &bad).is_some(),
            "Claude sealed seat must refuse {bad:?}"
        );
    }
    assert!(
        names_reach_widening(
            AgentKind::Codex,
            sealed,
            &["-c".into(), "mcp_servers.mail.url=http://x".into()]
        )
        .is_some()
    );
}

/// Legacy persisted `Caps` (and `Seat.caps`) JSON without the `reach` field deserializes cleanly as `Reach::default()`.
#[test]
fn legacy_seat_caps_json_without_reach_deserializes_cleanly() {
    let legacy_caps_json = r#"{
        "write": true,
        "permission": "ask",
        "depth": 1,
        "spawn": true,
        "owner_mcp": false
    }"#;
    let caps: Caps = serde_json::from_str(legacy_caps_json).unwrap();
    assert_eq!(caps.reach, Reach::default());
    assert!(caps.write);
    assert_eq!(caps.permission, PermissionChoice::Ask);
    assert_eq!(caps.depth, 1);

    let legacy_seat_with_caps = r#"{
        "session": "s-old",
        "name": "Builder",
        "role": "builder",
        "writes": true,
        "at": 42,
        "caps": {
            "write": true,
            "permission": "accept-edits",
            "depth": 1,
            "spawn": true,
            "owner_mcp": false
        }
    }"#;
    let seat: Seat = serde_json::from_str(legacy_seat_with_caps).unwrap();
    let parsed_caps = seat.caps.expect("legacy Seat.caps must deserialize");
    assert_eq!(parsed_caps.reach, Reach::default());
    assert_eq!(parsed_caps.permission, PermissionChoice::AcceptEdits);
}
