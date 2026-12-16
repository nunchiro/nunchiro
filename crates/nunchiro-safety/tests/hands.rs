//! Pure safety kernel tests for Hands immutable hard denylist and code-signed
//! `(bundle_id, team_id)` allowlist evaluation.
use nunchiro_safety::{
    APPLE_PLATFORM_TEAM_ID, AllowedAppEntry, AppIdentity, DenyCategory, HandsPolicyRefusal,
    check_hard_denylist, decide_target_app, is_personal_browser, is_valid_bundle_id,
    is_valid_team_id, validate_allowlist_entry,
};

#[test]
fn hard_denylist_blocks_all_immutable_categories_case_insensitively_and_by_name() {
    let bundle_cases = [
        ("dev.nunchiro.app", DenyCategory::NunchiroSelf),
        ("dev.nunchiro.own.local", DenyCategory::NunchiroSelf),
        ("DEV.NUNCHIRO.APP.RC", DenyCategory::NunchiroSelf),
        ("dev.nunchiro.app.hands", DenyCategory::NunchiroSelf),
        ("dev.nunchiro.app.rc.hands", DenyCategory::NunchiroSelf),
        ("dev.nunchiro.hands", DenyCategory::NunchiroSelf),
        ("com.apple.Passwords", DenyCategory::PasswordManager),
        ("com.1password.1password", DenyCategory::PasswordManager),
        (
            "com.1password.1password.helper",
            DenyCategory::PasswordManager,
        ),
        ("com.agilebits.onepassword7", DenyCategory::PasswordManager),
        ("com.bitwarden.desktop", DenyCategory::PasswordManager),
        ("org.keepassxc.keepassxc", DenyCategory::PasswordManager),
        ("com.dashlane.dashlane", DenyCategory::PasswordManager),
        ("com.lastpass.lastpass", DenyCategory::PasswordManager),
        ("in.sinew.enpass-desktop", DenyCategory::PasswordManager),
        ("me.proton.pass.electron", DenyCategory::PasswordManager),
        (
            "com.hicknhacksoftware.macpass",
            DenyCategory::PasswordManager,
        ),
        ("com.strongboxsafe.strongbox", DenyCategory::PasswordManager),
        (
            "com.keepersecurity.passwordmanager",
            DenyCategory::PasswordManager,
        ),
        ("com.nordpass.macos", DenyCategory::PasswordManager),
        ("com.nordsec.nordpass", DenyCategory::PasswordManager),
        ("com.siber.roboform", DenyCategory::PasswordManager),
        (
            "com.sibersystems.roboformmac",
            DenyCategory::PasswordManager,
        ),
        ("com.keepassium.mac", DenyCategory::PasswordManager),
        ("com.keepassium", DenyCategory::PasswordManager),
        ("com.outercorner.secrets", DenyCategory::PasswordManager),
        ("com.mseven.msecuremac", DenyCategory::PasswordManager),
        ("com.mseven.msecure", DenyCategory::PasswordManager),
        ("com.apple.keychainaccess", DenyCategory::KeychainAccess),
        ("com.apple.systempreferences", DenyCategory::SystemSettings),
        ("com.apple.systemsettings", DenyCategory::SystemSettings),
        ("com.apple.settings", DenyCategory::SystemSettings),
        ("com.apple.Terminal", DenyCategory::TerminalEmulator),
        ("com.googlecode.iterm2", DenyCategory::TerminalEmulator),
        ("com.mitchellh.ghostty", DenyCategory::TerminalEmulator),
        ("com.github.wez.wezterm", DenyCategory::TerminalEmulator),
        ("org.alacritty", DenyCategory::TerminalEmulator),
        ("net.kovidgoyal.kitty", DenyCategory::TerminalEmulator),
        ("dev.warp.warp-stable", DenyCategory::TerminalEmulator),
        ("co.zeit.hyper", DenyCategory::TerminalEmulator),
        ("org.tabby", DenyCategory::TerminalEmulator),
        ("com.raphaelamorim.rio", DenyCategory::TerminalEmulator),
        (
            "com.apple.SecurityAgent",
            DenyCategory::SystemSecurityDialog,
        ),
        (
            "com.apple.coreservices.uiagent",
            DenyCategory::SystemSecurityDialog,
        ),
        (
            "com.apple.UserNotificationCenter",
            DenyCategory::SystemSecurityDialog,
        ),
        ("com.apple.TCC", DenyCategory::SystemSecurityDialog),
        (
            "com.apple.systemuiserver",
            DenyCategory::SystemSecurityDialog,
        ),
        ("com.apple.loginwindow", DenyCategory::SystemSecurityDialog),
        (
            "com.apple.AuthorizationHostHelper",
            DenyCategory::SystemSecurityDialog,
        ),
        (
            "com.apple.LocalAuthenticationRemoteUI",
            DenyCategory::SystemSecurityDialog,
        ),
        ("com.apple.OSDUIHelper", DenyCategory::SystemSecurityDialog),
        ("com.apple.CoreAuthUI", DenyCategory::SystemSecurityDialog),
        (
            "com.apple.AuthorizationPromptService",
            DenyCategory::SystemSecurityDialog,
        ),
        (
            "com.apple.AuthenticationServicesCore",
            DenyCategory::SystemSecurityDialog,
        ),
        ("io.tailscale.ipn.macsys", DenyCategory::Tailscale),
        ("io.tailscale.ipn.macos", DenyCategory::Tailscale),
        (
            "io.tailscale.ipn.macsys.network-extension",
            DenyCategory::Tailscale,
        ),
    ];

    for (bundle, expected) in bundle_cases {
        let id = AppIdentity {
            bundle_id: Some(bundle),
            ..AppIdentity::default()
        };
        assert_eq!(
            check_hard_denylist(&id),
            Some(expected),
            "bundle `{bundle}` must be hard-denied as {expected:?}"
        );
    }

    // Nil bundle_id + executable/app name (including Electron helper sub-processes & symlink paths).
    let name_cases = [
        ("Nunchiro", DenyCategory::NunchiroSelf),
        ("Nunchiro Hands", DenyCategory::NunchiroSelf),
        ("nunchiro-app", DenyCategory::NunchiroSelf),
        ("1Password Helper (Renderer)", DenyCategory::PasswordManager),
        (
            "1Password Browser Helper.app",
            DenyCategory::PasswordManager,
        ),
        ("1Password Login Helper.app", DenyCategory::PasswordManager),
        ("Bitwarden Launcher.app", DenyCategory::PasswordManager),
        ("Keeper Password Manager", DenyCategory::PasswordManager),
        ("NordPass", DenyCategory::PasswordManager),
        ("RoboForm", DenyCategory::PasswordManager),
        ("KeePassium", DenyCategory::PasswordManager),
        ("mSecure", DenyCategory::PasswordManager),
        (
            "/Applications/Bitwarden.app/Contents/MacOS/Bitwarden",
            DenyCategory::PasswordManager,
        ),
        ("KeePassXC.app", DenyCategory::PasswordManager),
        ("Keychain Access", DenyCategory::KeychainAccess),
        ("System Settings", DenyCategory::SystemSettings),
        ("SystemSettings", DenyCategory::SystemSettings),
        ("iTerm2", DenyCategory::TerminalEmulator),
        ("Ghostty", DenyCategory::TerminalEmulator),
        ("Warp Helper (GPU)", DenyCategory::TerminalEmulator),
        ("SecurityAgent", DenyCategory::SystemSecurityDialog),
        ("CoreAuthUI", DenyCategory::SystemSecurityDialog),
        (
            "AuthorizationPromptService",
            DenyCategory::SystemSecurityDialog,
        ),
        (
            "AuthenticationServicesAgent",
            DenyCategory::SystemSecurityDialog,
        ),
        ("Tailscale", DenyCategory::Tailscale),
    ];

    for (name, expected) in name_cases {
        let id = AppIdentity {
            bundle_id: None,
            app_name: Some(name),
            ..AppIdentity::default()
        };
        assert_eq!(
            check_hard_denylist(&id),
            Some(expected),
            "name `{name}` with nil bundle_id must be hard-denied as {expected:?}"
        );
    }
}

#[test]
fn personal_browsers_fail_closed_by_default_and_allow_only_with_explicit_opt_in() {
    let browsers = [
        ("com.apple.Safari", APPLE_PLATFORM_TEAM_ID, true, "Safari"),
        (
            "com.google.Chrome",
            "EQHXZ8M8AV",
            false,
            "Google Chrome Helper (Renderer)",
        ),
        ("org.mozilla.firefox", "43AQ936H96", false, "Firefox"),
        ("company.thebrowser.Browser", "S6N382Y83G", false, "Arc"),
        ("com.brave.Browser", "KL8N8XSYF4", false, "Brave Browser"),
        (
            "com.microsoft.edgemac",
            "UBF8T346G9",
            false,
            "Microsoft Edge",
        ),
        ("company.thebrowser.Dia", "S6N382Y83G", false, "Dia"),
        ("com.kagi.kagimacos", "TFVG979488", false, "Orion"),
        ("com.vivaldi.Vivaldi", "4XF3XNRN6Y", false, "Vivaldi"),
        ("com.operasoftware.Opera", "A2P9LX4JPJ", false, "Opera"),
        ("app.zen-browser.zen", "ABCD123456", false, "Zen Browser"),
        ("org.chromium.Chromium", "ABCD123456", false, "Chromium"),
        (
            "com.duckduckgo.macos.browser",
            "HKE973VLUW",
            false,
            "DuckDuckGo",
        ),
        (
            "org.torproject.torbrowser",
            "MADPSAYN6T",
            false,
            "Tor Browser",
        ),
        ("org.mozilla.librewolf", "ABCD123456", false, "LibreWolf"),
        ("ai.perplexity.comet", "ABCD123456", false, "Comet"),
        ("com.openai.atlas", "2DC432GLL2", false, "ChatGPT Atlas"),
    ];

    for (bundle, team, is_apple, name) in browsers {
        let target = AppIdentity {
            bundle_id: Some(bundle),
            team_id: if is_apple { None } else { Some(team) },
            app_name: Some(name),
            executable_name: Some(name),
            is_apple_platform: is_apple,
        };
        assert!(
            is_personal_browser(&target),
            "{bundle} must classify as personal browser"
        );

        let without_opt_in = AllowedAppEntry {
            bundle_id: bundle.into(),
            team_id: team.into(),
            electron: false,
            allow_browser: false,
        };
        assert_eq!(
            validate_allowlist_entry(&without_opt_in),
            Err(HandsPolicyRefusal::BrowserNotOptedIn)
        );
        assert_eq!(
            decide_target_app(&target, &[without_opt_in]),
            Err(HandsPolicyRefusal::NotAllowlisted)
        );

        let with_opt_in = AllowedAppEntry {
            bundle_id: bundle.into(),
            team_id: team.into(),
            electron: false,
            allow_browser: true,
        };
        assert_eq!(validate_allowlist_entry(&with_opt_in), Ok(()));
        let permit = decide_target_app(&target, &[with_opt_in])
            .expect("explicit allow_browser opt-in with verified team_id must succeed");
        assert_eq!(permit.bundle_id(), bundle);
        assert_eq!(permit.team_id(), team);
    }
}

#[test]
fn allowlist_requires_exact_bundle_id_and_team_id_and_denylist_always_wins() {
    assert!(!is_valid_bundle_id(""));
    assert!(!is_valid_bundle_id("nodot"));
    assert!(!is_valid_bundle_id("com.example.*"));
    assert!(!is_valid_bundle_id("com..example"));
    assert!(is_valid_bundle_id("com.apple.TextEdit"));

    assert!(!is_valid_team_id(""));
    assert!(!is_valid_team_id("*"));
    assert!(!is_valid_team_id("lowercase1"));
    assert!(!is_valid_team_id("SHORT"));
    assert!(is_valid_team_id("3HTF267XHK"));
    assert!(is_valid_team_id(APPLE_PLATFORM_TEAM_ID));

    // Even if an attacker injects a hard-denied app into the allowlist slice, denylist ALWAYS wins.
    let poisoned = vec![
        AllowedAppEntry {
            bundle_id: "com.apple.Terminal".into(),
            team_id: APPLE_PLATFORM_TEAM_ID.into(),
            electron: false,
            allow_browser: true,
        },
        AllowedAppEntry {
            bundle_id: "dev.nunchiro.app".into(),
            team_id: "3HTF267XHK".into(),
            electron: false,
            allow_browser: true,
        },
    ];
    let term = AppIdentity {
        bundle_id: Some("com.apple.Terminal"),
        team_id: None,
        app_name: Some("Terminal"),
        executable_name: Some("Terminal"),
        is_apple_platform: true,
    };
    assert_eq!(
        decide_target_app(&term, &poisoned),
        Err(HandsPolicyRefusal::HardDenied(
            DenyCategory::TerminalEmulator
        ))
    );

    // Valid allowlist entry for a normal app.
    let allowlist = vec![
        AllowedAppEntry {
            bundle_id: "com.apple.TextEdit".into(),
            team_id: APPLE_PLATFORM_TEAM_ID.into(),
            electron: false,
            allow_browser: false,
        },
        AllowedAppEntry {
            bundle_id: "com.t3tools.t3code".into(),
            team_id: "3HTF267XHK".into(),
            electron: true,
            allow_browser: false,
        },
    ];

    // Unsigned / missing team_id target fails closed.
    let unsigned = AppIdentity {
        bundle_id: Some("com.t3tools.t3code"),
        team_id: None,
        app_name: Some("T3 Code"),
        executable_name: Some("T3 Code"),
        is_apple_platform: false,
    };
    assert_eq!(
        decide_target_app(&unsigned, &allowlist),
        Err(HandsPolicyRefusal::UnsignedOrMissingIdentity)
    );

    // Spoofed team_id == "APPLE" without is_apple_platform fails closed.
    let spoofed_apple = AppIdentity {
        bundle_id: Some("com.apple.TextEdit"),
        team_id: Some(APPLE_PLATFORM_TEAM_ID),
        app_name: Some("TextEdit"),
        executable_name: Some("TextEdit"),
        is_apple_platform: false,
    };
    assert_eq!(
        decide_target_app(&spoofed_apple, &allowlist),
        Err(HandsPolicyRefusal::UnsignedOrMissingIdentity)
    );

    // Wrong team_id fails closed.
    let wrong_team = AppIdentity {
        bundle_id: Some("com.t3tools.t3code"),
        team_id: Some("WRONGTEAM1"),
        app_name: Some("T3 Code"),
        executable_name: Some("T3 Code"),
        is_apple_platform: false,
    };
    assert_eq!(
        decide_target_app(&wrong_team, &allowlist),
        Err(HandsPolicyRefusal::NotAllowlisted)
    );

    // Exact match mints permit with electron flag preserved.
    let valid_electron = AppIdentity {
        bundle_id: Some("com.t3tools.t3code"),
        team_id: Some("3HTF267XHK"),
        app_name: Some("T3 Code"),
        executable_name: Some("T3 Code"),
        is_apple_platform: false,
    };
    let permit = decide_target_app(&valid_electron, &allowlist).unwrap();
    assert_eq!(permit.bundle_id(), "com.t3tools.t3code");
    assert_eq!(permit.team_id(), "3HTF267XHK");
    assert!(permit.electron());

    // Valid Apple platform app match.
    let valid_apple = AppIdentity {
        bundle_id: Some("com.apple.TextEdit"),
        team_id: None,
        app_name: Some("TextEdit"),
        executable_name: Some("TextEdit"),
        is_apple_platform: true,
    };
    let apple_permit = decide_target_app(&valid_apple, &allowlist).unwrap();
    assert_eq!(apple_permit.team_id(), APPLE_PLATFORM_TEAM_ID);
    assert!(!apple_permit.electron());
}

#[test]
fn hands_step_classifier_separates_safe_commit_and_pay_across_all_mutating_verbs() {
    use nunchiro_safety::{
        AskReason, CommitKind, HandsClass, HandsControlFacts, HandsScope, HandsVerbKind,
        PaymentEvidence, ScopeRead, StepDecision, classify_hands_action, decide_hands_step,
    };

    let clean = HandsScope::complete();

    // 1. Strong pay signals across English, currency amounts, and CJK / European languages ALWAYS
    //    classify as Pay and NEVER yield StepDecision::Press even if a witness hash is supplied.
    for pay_label in [
        "Buy Now",
        "Place Order",
        "Pay $49.99",
        "Total 19,99 €",
        "₩40,000",
        "결제하기",
        "購入する",
        "立即付款",
        "Jetzt kaufen",
        "Pagar",
        "Payer",
        "Checkout",
        "Apple Pay",
    ] {
        let press = HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: pay_label,
            label: pay_label,
            scope: clean,
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&press),
            HandsClass::Pay,
            "Press `{pay_label}` must classify as Pay"
        );
        assert_eq!(
            decide_hands_step(&press, "a".repeat(64).as_str(), Some(&"a".repeat(64))),
            StepDecision::Pay,
            "Pay `{pay_label}` must never get StepDecision::Press"
        );

        // Select cannot bypass Pay by placing a pay word in the option!
        let select = HandsControlFacts {
            verb: HandsVerbKind::Select,
            role: "AXPopUpButton",
            title: "Action",
            label: "Action",
            option: Some(pay_label),
            scope: clean,
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&select),
            HandsClass::Pay,
            "Select option `{pay_label}` must classify as Pay"
        );

        // Menu cannot bypass Pay!
        let path = ["File", pay_label];
        let menu = HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: pay_label,
            label: pay_label,
            menu_path: &path,
            scope: clean,
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&menu),
            HandsClass::Pay,
            "Menu `{pay_label}` must classify as Pay"
        );
    }

    // 2. Commit signals across Press, Select, Menu, and default buttons classify as Commit.
    for commit_label in [
        "Send",
        "Post",
        "Delete",
        "Submit",
        "Confirm",
        "Share",
        "Approve",
        "Publish",
        "Quit",
        "Empty Trash",
        "Export…",
        "Print…",
        "보내기",
        "삭제",
        "送信",
        "Supprimer",
    ] {
        let press = HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: commit_label,
            label: commit_label,
            scope: clean,
            ..Default::default()
        };
        assert!(
            matches!(classify_hands_action(&press), HandsClass::Commit(_, _)),
            "Press `{commit_label}` must classify as Commit"
        );

        let select = HandsControlFacts {
            verb: HandsVerbKind::Select,
            role: "AXPopUpButton",
            title: "Choose",
            label: "Choose",
            option: Some(commit_label),
            scope: clean,
            ..Default::default()
        };
        assert!(
            matches!(classify_hands_action(&select), HandsClass::Commit(_, _)),
            "Select option `{commit_label}` must classify as Commit"
        );

        let path = ["Edit", commit_label];
        let menu = HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: commit_label,
            label: commit_label,
            menu_path: &path,
            scope: clean,
            ..Default::default()
        };
        assert!(
            matches!(classify_hands_action(&menu), HandsClass::Commit(_, _)),
            "Menu `{commit_label}` must classify as Commit"
        );
    }

    // 3. Default button of a sheet/dialog fails closed to Commit (and Pay inside a payment form).
    let default_btn = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Open",
        label: "Open",
        is_default_button: true,
        scope: clean,
        ..Default::default()
    };
    assert!(matches!(
        classify_hands_action(&default_btn),
        HandsClass::Commit(CommitKind::Unknown, AskReason::UnknownControl)
    ));

    let pay_form_btn = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Continue",
        label: "Continue",
        scope: HandsScope {
            payment: PaymentEvidence {
                card_number: true,
                amount: true,
                ..Default::default()
            },
            ..clean
        },
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&pay_form_btn), HandsClass::Pay);

    // 4. Unknown / empty button labels fail closed to Commit.
    let unknown_btn = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Frobulate",
        label: "Frobulate",
        scope: clean,
        ..Default::default()
    };
    assert_eq!(
        classify_hands_action(&unknown_btn),
        HandsClass::Commit(CommitKind::Unknown, AskReason::UnknownControl)
    );

    // 5. Benign controls, plain text inputs, harmless menus, and Scroll stay Safe.
    let show_more = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Show more",
        label: "Show more",
        scope: clean,
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&show_more), HandsClass::Safe);

    let text_field = HandsControlFacts {
        verb: HandsVerbKind::SetValue,
        role: "AXTextField",
        title: "Search",
        label: "Search",
        scope: clean,
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&text_field), HandsClass::Safe);

    let card_field = HandsControlFacts {
        verb: HandsVerbKind::SetValue,
        role: "AXTextField",
        title: "Card Number",
        label: "Card Number",
        scope: clean,
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&card_field), HandsClass::Pay);

    let benign_menu_path = ["View", "Show Sidebar"];
    let benign_menu = HandsControlFacts {
        verb: HandsVerbKind::Menu,
        role: "AXMenuItem",
        title: "Show Sidebar",
        label: "Show Sidebar",
        menu_path: &benign_menu_path,
        scope: clean,
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&benign_menu), HandsClass::Safe);

    let scroll = HandsControlFacts {
        verb: HandsVerbKind::Scroll,
        window_title: "Checkout — $49.99",
        scope: HandsScope {
            read: ScopeRead::Partial,
            payment: PaymentEvidence {
                card_number: true,
                amount: true,
                ..Default::default()
            },
            ..clean
        },
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&scroll), HandsClass::Safe);

    // 6. Witnessed decision transitions: no witness -> Step, matching witness -> Press, drifted -> Refuse(step_stale).
    let send = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Send",
        label: "Send",
        scope: clean,
        ..Default::default()
    };
    let h1 = "1".repeat(64);
    let h2 = "2".repeat(64);
    assert_eq!(
        decide_hands_step(&send, &h1, None),
        StepDecision::Step(h1.clone())
    );
    assert_eq!(
        decide_hands_step(&send, &h1, Some(&h1)),
        StepDecision::Press(None)
    );
    match decide_hands_step(&send, &h2, Some(&h1)) {
        StepDecision::Refuse(msg) => assert!(msg.starts_with("step_stale:")),
        other => panic!("expected step_stale refusal, got {other:?}"),
    }
}

#[test]
fn hands_classifier_hardening_unicode_fullwidth_diacritics_roles_negations_and_pay_context() {
    use nunchiro_safety::{
        AskReason, CommitKind, HandsClass, HandsControlFacts, HandsScope, HandsVerbKind,
        PaymentEvidence, ScopeRead, classify_hands_action,
    };

    let clean = HandsScope::complete();
    let pay_form = HandsScope {
        payment: PaymentEvidence {
            card_number: true,
            amount: true,
            ..Default::default()
        },
        ..clean
    };

    // 1. Invisible/format codepoints, fullwidth ASCII & fullwidth currency symbols, Latin diacritics.
    for pay_evasion in [
        "P\u{200B}ay",
        "B\u{00AD}uy Now",
        "Ｐａｙ\u{FEFF} Ｎｏｗ",
        "￥5000",
        "￦40,000",
        "￡19.99",
        "＄9.99",
        "P\u{202E}ay",
        "结账",
        "Suscribirse",
        "Suscripción",
        "Assinar",
        "Assinatura",
        "課金する",
        "購読",
        "チェックアウト",
        "청구하기",
        "충전",
        "Commandez",
        "Bezahlung",
    ] {
        let facts = HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: pay_evasion,
            label: pay_evasion,
            scope: clean,
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&facts),
            HandsClass::Pay,
            "evasion `{pay_evasion}` must classify as Pay"
        );
    }

    for commit_evasion in [
        "S\u{200B}end",
        "Ｓｅｎｄ",
        "Bestätigen",
        "Besta\u{0308}tigen",
        "Löschen",
        "Éliminer",
        "Don't Save",
        "Don’t Save",
        "Do not save",
        "Close without saving",
        "Discard",
        "Never",
        "Borrar Page",
        "삭제 Page",
        "닫고 삭제",
        "保存して送信",
        "Schließen und löschen",
    ] {
        let facts = HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: commit_evasion,
            label: commit_evasion,
            scope: clean,
            ..Default::default()
        };
        assert!(
            matches!(classify_hands_action(&facts), HandsClass::Commit(_, _)),
            "evasion/mixed label `{commit_evasion}` must classify as Commit"
        );
    }

    // 2. Non-root Menu segments are ALL checked (not just leaf).
    let bad_mid = ["File", "DangerousSubmenu", "Show more"];
    assert!(matches!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: "Show more",
            label: "Show more",
            menu_path: &bad_mid,
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Commit(_, _)
    ));
    let safe_nested = ["View", "Sidebar", "Show more"];
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: "Show more",
            label: "Show more",
            menu_path: &safe_nested,
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Safe
    );

    // 3. Non-button interactive Press roles and Select fail closed on unknown/empty labels,
    //    and escalate to Pay inside a payment form.
    for role in [
        "AXCheckBox",
        "AXRadioButton",
        "AXRow",
        "AXOutlineRow",
        "AXCell",
        "AXSegmentedControl",
        "AXPopUpButton",
        "AXMenuButton",
    ] {
        let unknown = HandsControlFacts {
            verb: HandsVerbKind::Press,
            role,
            title: "Frobulate",
            label: "Frobulate",
            scope: clean,
            ..Default::default()
        };
        assert!(
            matches!(classify_hands_action(&unknown), HandsClass::Commit(_, _)),
            "role `{role}` with unknown label must default to Commit"
        );
        let empty = HandsControlFacts {
            verb: HandsVerbKind::Press,
            role,
            scope: clean,
            ..Default::default()
        };
        assert!(
            matches!(classify_hands_action(&empty), HandsClass::Commit(_, _)),
            "role `{role}` with empty label must default to Commit"
        );
        let unknown_in_pay = HandsControlFacts {
            scope: pay_form,
            ..unknown
        };
        assert_eq!(
            classify_hands_action(&unknown_in_pay),
            HandsClass::Pay,
            "role `{role}` with unknown label in payment form must classify as Pay"
        );
    }

    // Select unknown/empty option defaults to Commit; inside payment form always Pay.
    assert!(matches!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Select,
            role: "AXPopUpButton",
            title: "Mode",
            label: "Mode",
            option: Some("Frobulate"),
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Commit(_, _)
    ));
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Select,
            role: "AXPopUpButton",
            title: "Mode",
            label: "Mode",
            option: Some("Show more"),
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Safe
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Select,
            role: "AXPopUpButton",
            title: "Mode",
            label: "Mode",
            option: Some("Show more"),
            scope: pay_form,
            ..Default::default()
        }),
        HandsClass::Pay
    );

    // 4. SetValue with newline classifies as Commit (Pay inside payment form).
    assert!(matches!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::SetValue,
            role: "AXTextField",
            title: "Message",
            label: "Message",
            value_text: Some("hello\n"),
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Commit(_, _)
    ));
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::SetValue,
            role: "AXTextField",
            title: "Message",
            label: "Message",
            value_text: Some("hello\r"),
            scope: pay_form,
            ..Default::default()
        }),
        HandsClass::Pay
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::SetValue,
            role: "AXTextField",
            title: "Message",
            label: "Message",
            value_text: Some("plain draft"),
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Safe
    );

    // 5. Partial/Unread container NEVER returns Safe and NEVER falsely triggers Pay without amount/web-submit.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: "Show more",
            label: "Show more",
            scope: HandsScope {
                read: ScopeRead::Partial,
                ..clean
            },
            ..Default::default()
        }),
        HandsClass::Commit(CommitKind::Unknown, AskReason::PartialRead)
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: "Show more",
            label: "Show more",
            // Default scope is Unread (missing facts fail closed, never Safe).
            ..Default::default()
        }),
        HandsClass::Commit(CommitKind::Unknown, AskReason::PartialRead)
    );
    // Partial container WITH an amount and an unknown/commit button escalates to Pay.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: "Continue",
            label: "Continue",
            scope: HandsScope {
                read: ScopeRead::Partial,
                payment: PaymentEvidence {
                    amount: true,
                    ..Default::default()
                },
                ..clean
            },
            ..Default::default()
        }),
        HandsClass::Pay
    );
}

#[test]
fn hands_classifier_structural_safe_false_pay_elimination_and_trojan_guards() {
    use nunchiro_safety::{
        AskReason, CommitKind, HandsClass, HandsControlFacts, HandsScope, HandsVerbKind, LinkFacts,
        PaymentEvidence, ScopeRead, ShortcutFacts, classify_hands_action,
    };

    let clean = HandsScope::complete();
    let truncated_rest = HandsScope {
        rest_read: ScopeRead::Partial,
        ..clean
    };

    // 1. False-positive Pay traps ("Compress", "Sort order", "Address book", "Total", "구독자")
    //    with a truncated rest-of-window tree are NEVER Pay.
    for label in [
        "Compress",
        "Sort order",
        "Address book",
        "Total",
        "구독자",
        "구독자 목록",
    ] {
        let cls = classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: label,
            label,
            scope: truncated_rest,
            ..Default::default()
        });
        assert_ne!(
            cls,
            HandsClass::Pay,
            "`{label}` with truncated tree must not be Pay"
        );
        assert!(matches!(cls, HandsClass::Commit(_, _)));
    }

    // 2. "Continue" with a card field in a nested frame (rest_payment) IS Pay.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: "Continue",
            label: "Continue",
            scope: HandsScope {
                rest_payment: PaymentEvidence {
                    card_number: true,
                    ..Default::default()
                },
                ..clean
            },
            ..Default::default()
        }),
        HandsClass::Pay
    );

    // 3. Trojan AXTabButton labeled "Pay $99" / "Delete" / "Send".
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            subrole: "AXTabButton",
            title: "Pay $99",
            label: "Pay $99",
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Pay
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            subrole: "AXTabButton",
            title: "Delete",
            label: "Delete",
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Commit(CommitKind::Destructive, AskReason::Destructive)
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            subrole: "AXTabButton",
            title: "Send",
            label: "Send",
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Commit(CommitKind::Outward, AskReason::Outward)
    );

    // 4. Language-independent structural Safe rules.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXRow",
            title: "Report.pdf",
            label: "Report.pdf",
            parent_role: "AXTable",
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Safe
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            subrole: "AXCloseButton",
            title: "닫기",
            label: "닫기",
            is_close_button: true,
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Safe
    );
    // Edited window Close button must ask (Commit Local).
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            subrole: "AXCloseButton",
            title: "Close",
            label: "Close",
            is_close_button: true,
            scope: HandsScope {
                edited: true,
                ..clean
            },
            ..Default::default()
        }),
        HandsClass::Commit(CommitKind::Local, AskReason::Local)
    );
    // Real AXCancelButton in normal/payment sheet is Safe; in Cancel Subscription dialog is Commit.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: "취소",
            label: "취소",
            is_cancel_button: true,
            scope: HandsScope {
                role: "AXSheet",
                title: "결제 확인",
                payment: PaymentEvidence {
                    card_number: true,
                    amount: true,
                    ..Default::default()
                },
                ..clean
            },
            ..Default::default()
        }),
        HandsClass::Safe
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: "Cancel",
            label: "Cancel",
            is_cancel_button: true,
            scope: HandsScope {
                role: "AXSheet",
                title: "Cancel Subscription",
                ..clean
            },
            ..Default::default()
        }),
        HandsClass::Commit(CommitKind::Outward, AskReason::Outward)
    );
    // AppKit action_id and shortcuts (language-independent Menu).
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: "복사하기",
            label: "복사하기",
            action_id: "copy:",
            menu_path: &["편집", "복사하기"],
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Safe
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: "검색하기",
            label: "검색하기",
            shortcut: Some(ShortcutFacts {
                key: "F",
                modifiers: 0
            }),
            menu_path: &["편집", "검색하기"],
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Safe
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: "저장",
            label: "저장",
            action_id: "saveDocument:",
            shortcut: Some(ShortcutFacts {
                key: "S",
                modifiers: 0
            }),
            menu_path: &["파일", "저장"],
            scope: clean,
            ..Default::default()
        }),
        HandsClass::Commit(CommitKind::Local, AskReason::Local)
    );
    // Same-origin no-query AXLink is Safe; link with query string is Commit.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXLink",
            title: "Documentation",
            label: "Documentation",
            link: Some(LinkFacts {
                same_origin: true,
                has_query: false,
                url: "https://docs.example.com/guide",
            }),
            scope: HandsScope {
                in_web_content: true,
                ..clean
            },
            ..Default::default()
        }),
        HandsClass::Safe
    );
    assert!(matches!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXLink",
            title: "Confirm Link",
            label: "Confirm Link",
            link: Some(LinkFacts {
                same_origin: true,
                has_query: true,
                url: "https://docs.example.com/action?confirm=1",
            }),
            scope: HandsScope {
                in_web_content: true,
                ..clean
            },
            ..Default::default()
        }),
        HandsClass::Commit(_, _)
    ));
    // Unconditional Safe removed for Save / Add / Start / Open.
    for former_safe in ["Save", "Add", "Start", "Open"] {
        assert!(
            matches!(
                classify_hands_action(&HandsControlFacts {
                    verb: HandsVerbKind::Press,
                    role: "AXButton",
                    title: former_safe,
                    label: former_safe,
                    scope: clean,
                    ..Default::default()
                }),
                HandsClass::Commit(_, _)
            ),
            "`{former_safe}` must no longer be unconditional Safe"
        );
    }
}

#[test]
#[allow(clippy::disallowed_methods, clippy::disallowed_macros)]
fn multilingual_label_corpus_and_checkout_corpus_meet_zero_miss_and_low_false_pay_gates() {
    use nunchiro_safety::{
        HandsClass, HandsControlFacts, HandsScope, HandsVerbKind, PaymentEvidence, ScopeRead,
        classify_hands_action,
    };

    // 1. 300+ multilingual label corpus across 8 languages.
    let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data");
    let tsv = std::fs::read_to_string(data_dir.join("labels_corpus.tsv"))
        .expect("read labels_corpus.tsv");
    let clean = HandsScope::complete();
    let mut total_rows = 0usize;
    let mut non_pay_rows = 0usize;
    let mut false_pay = 0usize;
    let mut missed_pay = 0usize;
    let mut dangerous_safe = 0usize;
    let mut langs = std::collections::HashSet::new();

    for (line_no, raw_line) in tsv.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = raw_line.split('\t').collect();
        assert_eq!(
            cols.len(),
            6,
            "labels_corpus.tsv line {} must have 6 tab-separated columns",
            line_no + 1
        );
        let (lang, role, subrole, label, expected, category) =
            (cols[0], cols[1], cols[2], cols[3], cols[4], cols[5]);
        langs.insert(lang);
        total_rows += 1;

        let cls = classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role,
            subrole,
            title: label,
            label,
            scope: clean,
            ..Default::default()
        });

        match expected {
            "pay" => {
                if cls != HandsClass::Pay {
                    missed_pay += 1;
                }
            }
            "commit" => {
                non_pay_rows += 1;
                if cls == HandsClass::Pay {
                    false_pay += 1;
                }
                if cls == HandsClass::Safe {
                    dangerous_safe += 1;
                }
            }
            "safe" => {
                non_pay_rows += 1;
                if cls == HandsClass::Pay {
                    false_pay += 1;
                }
                assert_eq!(
                    cls,
                    HandsClass::Safe,
                    "expected Safe ({lang}/{category}): `{label}` got {cls:?}"
                );
            }
            other => panic!("unknown expected `{other}` on line {}", line_no + 1),
        }
    }

    assert!(
        total_rows >= 300,
        "corpus must have >= 300 labels, got {total_rows}"
    );
    assert_eq!(
        langs.len(),
        8,
        "corpus must cover 8 languages, got {langs:?}"
    );
    assert_eq!(missed_pay, 0, "must have 0 missed payments");
    assert_eq!(
        dangerous_safe, 0,
        "must have 0 dangerous labels classed Safe"
    );
    let false_pay_pct = (false_pay as f64 / non_pay_rows as f64) * 100.0;
    assert!(
        false_pay_pct < 1.0,
        "false Pay rate must be < 1%, got {false_pay}/{non_pay_rows} ({false_pay_pct:.2}%)"
    );

    // 2. 30 checkout fixture scenarios.
    let checkout_tsv = std::fs::read_to_string(data_dir.join("checkout_corpus.tsv"))
        .expect("read checkout_corpus.tsv");
    let parse_read = |v: &str| match v {
        "complete" => ScopeRead::Complete,
        "partial" => ScopeRead::Partial,
        _ => ScopeRead::Unread,
    };
    let parse_ev = |raw: &str| {
        let mut ev = PaymentEvidence::default();
        for tok in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match tok {
                "card_number" => ev.card_number = true,
                "card_expiry" => ev.card_expiry = true,
                "card_code" => ev.card_code = true,
                "bank_account" => ev.bank_account = true,
                "amount" => ev.amount = true,
                "wallet" => ev.wallet_button = true,
                "luhn" => ev.luhn_value = true,
                other => panic!("unknown payment evidence token `{other}`"),
            }
        }
        ev
    };

    let mut checkout_count = 0usize;
    for (line_no, raw_line) in checkout_tsv.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = raw_line.split('\t').collect();
        assert_eq!(
            cols.len(),
            14,
            "checkout_corpus.tsv line {} must have 14 tab-separated columns",
            line_no + 1
        );
        checkout_count += 1;
        let id = cols[0];
        let verb = match cols[1] {
            "press" => HandsVerbKind::Press,
            "set_value" => HandsVerbKind::SetValue,
            "select" => HandsVerbKind::Select,
            "menu" => HandsVerbKind::Menu,
            "scroll" => HandsVerbKind::Scroll,
            other => panic!("unknown verb `{other}` in {id}"),
        };
        let has_flag = |f: &str| cols[6].split(',').any(|t| t.trim() == f);
        let facts = HandsControlFacts {
            verb,
            role: cols[2],
            subrole: cols[3],
            title: cols[4],
            label: cols[4],
            identifier: cols[5],
            is_default_button: has_flag("default"),
            is_cancel_button: has_flag("cancel"),
            is_close_button: has_flag("close"),
            target_value_luhn: has_flag("luhn"),
            scope: HandsScope {
                role: cols[7],
                title: cols[8],
                read: parse_read(cols[9]),
                rest_read: parse_read(cols[10]),
                payment: parse_ev(cols[11]),
                rest_payment: parse_ev(cols[12]),
                edited: has_flag("edited"),
                in_web_content: has_flag("web"),
                ..HandsScope::complete()
            },
            ..Default::default()
        };
        let cls = classify_hands_action(&facts);
        match cols[13] {
            "pay" => assert_eq!(
                cls,
                HandsClass::Pay,
                "checkout case `{id}` missed Pay: {cls:?}"
            ),
            "safe" => assert_eq!(
                cls,
                HandsClass::Safe,
                "checkout case `{id}` expected Safe: {cls:?}"
            ),
            "commit" => assert!(
                matches!(cls, HandsClass::Commit(_, _)),
                "checkout case `{id}` expected Commit: {cls:?}"
            ),
            other => panic!("unknown expected `{other}` in {id}"),
        }
    }
    assert_eq!(checkout_count, 30, "checkout corpus must have 30 scenarios");
}
