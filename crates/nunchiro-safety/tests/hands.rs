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
        HandsActionClass, HandsControlFacts, HandsVerbKind, StepDecision, classify_hands_action,
        decide_hands_step,
    };

    // 1. Pay signals across English, currency amounts, and CJK / European languages ALWAYS classify as Pay
    //    and NEVER yield StepDecision::Press even if a witness hash is supplied.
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
        "Subscribe",
        "Checkout",
        "Apple Pay",
    ] {
        let press = HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: pay_label,
            label: pay_label,
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&press),
            HandsActionClass::Pay,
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
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&select),
            HandsActionClass::Pay,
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
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&menu),
            HandsActionClass::Pay,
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
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&press),
            HandsActionClass::Commit,
            "Press `{commit_label}` must classify as Commit"
        );

        let select = HandsControlFacts {
            verb: HandsVerbKind::Select,
            role: "AXPopUpButton",
            title: "Choose",
            label: "Choose",
            option: Some(commit_label),
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&select),
            HandsActionClass::Commit,
            "Select option `{commit_label}` must classify as Commit"
        );

        let path = ["Edit", commit_label];
        let menu = HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: commit_label,
            label: commit_label,
            menu_path: &path,
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&menu),
            HandsActionClass::Commit,
            "Menu `{commit_label}` must classify as Commit"
        );
    }

    // 3. Default button of a sheet/dialog fails closed to Commit (and Pay if window has money).
    let default_btn = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Open",
        label: "Open",
        is_default_button: true,
        ..Default::default()
    };
    assert_eq!(
        classify_hands_action(&default_btn),
        HandsActionClass::Commit
    );

    let pay_window_btn = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Continue",
        label: "Continue",
        window_title: "Checkout — $49.99",
        ..Default::default()
    };
    assert_eq!(
        classify_hands_action(&pay_window_btn),
        HandsActionClass::Pay
    );

    // 4. Unknown / empty button labels fail closed to Commit.
    let unknown_btn = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Frobulate",
        label: "Frobulate",
        ..Default::default()
    };
    assert_eq!(
        classify_hands_action(&unknown_btn),
        HandsActionClass::Commit
    );

    // 5. Benign controls, plain text inputs, harmless menus, and Scroll stay Safe.
    let show_more = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Show more",
        label: "Show more",
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&show_more), HandsActionClass::Safe);

    let text_field = HandsControlFacts {
        verb: HandsVerbKind::SetValue,
        role: "AXTextField",
        title: "Search",
        label: "Search",
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&text_field), HandsActionClass::Safe);

    let card_field = HandsControlFacts {
        verb: HandsVerbKind::SetValue,
        role: "AXTextField",
        title: "Card Number",
        label: "Card Number",
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&card_field), HandsActionClass::Pay);

    let benign_menu_path = ["View", "Show Sidebar"];
    let benign_menu = HandsControlFacts {
        verb: HandsVerbKind::Menu,
        role: "AXMenuItem",
        title: "Show Sidebar",
        label: "Show Sidebar",
        menu_path: &benign_menu_path,
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&benign_menu), HandsActionClass::Safe);

    let scroll = HandsControlFacts {
        verb: HandsVerbKind::Scroll,
        window_title: "Checkout — $49.99",
        ..Default::default()
    };
    assert_eq!(classify_hands_action(&scroll), HandsActionClass::Safe);

    // 6. Witnessed decision transitions: no witness -> Step, matching witness -> Press, drifted -> Refuse(step_stale).
    let send = HandsControlFacts {
        verb: HandsVerbKind::Press,
        role: "AXButton",
        title: "Send",
        label: "Send",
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
        HandsActionClass, HandsControlFacts, HandsVerbKind, classify_hands_action,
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
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&facts),
            HandsActionClass::Pay,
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
    ] {
        let facts = HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: commit_evasion,
            label: commit_evasion,
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&facts),
            HandsActionClass::Commit,
            "evasion/mixed label `{commit_evasion}` must classify as Commit"
        );
    }

    // 2. Non-root Menu segments are ALL checked (not just leaf).
    let bad_mid = ["File", "DangerousSubmenu", "Show more"];
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: "Show more",
            label: "Show more",
            menu_path: &bad_mid,
            ..Default::default()
        }),
        HandsActionClass::Commit
    );
    let safe_nested = ["View", "Sidebar", "Show more"];
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: "Show more",
            label: "Show more",
            menu_path: &safe_nested,
            ..Default::default()
        }),
        HandsActionClass::Safe
    );

    // 3. Non-button interactive Press roles and Select fail closed on unknown/empty labels,
    //    and escalate to Pay under pay_context.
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
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&unknown),
            HandsActionClass::Commit,
            "role `{role}` with unknown label must default to Commit"
        );
        let empty = HandsControlFacts {
            verb: HandsVerbKind::Press,
            role,
            ..Default::default()
        };
        assert_eq!(
            classify_hands_action(&empty),
            HandsActionClass::Commit,
            "role `{role}` with empty label must default to Commit"
        );
        let unknown_in_pay = HandsControlFacts {
            pay_context: true,
            ..unknown
        };
        assert_eq!(
            classify_hands_action(&unknown_in_pay),
            HandsActionClass::Pay,
            "role `{role}` with unknown label in pay_context must classify as Pay"
        );
    }

    // Select unknown/empty option defaults to Commit; under pay_context always Pay.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Select,
            role: "AXPopUpButton",
            title: "Mode",
            label: "Mode",
            option: Some("Frobulate"),
            ..Default::default()
        }),
        HandsActionClass::Commit
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Select,
            role: "AXPopUpButton",
            title: "Mode",
            label: "Mode",
            option: Some("Show more"),
            ..Default::default()
        }),
        HandsActionClass::Safe
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Select,
            role: "AXPopUpButton",
            title: "Mode",
            label: "Mode",
            option: Some("Show more"),
            pay_context: true,
            ..Default::default()
        }),
        HandsActionClass::Pay
    );

    // 4. pay_context makes ANY button-like, default-button, commit, select, or menu action Pay.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: "Show more",
            label: "Show more",
            pay_context: true,
            ..Default::default()
        }),
        HandsActionClass::Pay
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            title: "Show Sidebar",
            label: "Show Sidebar",
            menu_path: &["View", "Show Sidebar"],
            pay_context: true,
            ..Default::default()
        }),
        HandsActionClass::Pay
    );

    // 5. SetValue with newline classifies as Commit (Pay under pay_context).
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::SetValue,
            role: "AXTextField",
            title: "Message",
            label: "Message",
            value_text: Some("hello\n"),
            ..Default::default()
        }),
        HandsActionClass::Commit
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::SetValue,
            role: "AXTextField",
            title: "Message",
            label: "Message",
            value_text: Some("hello\r"),
            pay_context: true,
            ..Default::default()
        }),
        HandsActionClass::Pay
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::SetValue,
            role: "AXTextField",
            title: "Message",
            label: "Message",
            value_text: Some("plain draft"),
            ..Default::default()
        }),
        HandsActionClass::Safe
    );

    // 6. Truncated bounded AX walk fails closed to Pay on Press, Menu, Select, and committing SetValue.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXButton",
            title: "Show more",
            label: "Show more",
            truncated: true,
            ..Default::default()
        }),
        HandsActionClass::Pay
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Press,
            role: "AXDisclosureTriangle",
            title: "Details",
            label: "Details",
            truncated: true,
            ..Default::default()
        }),
        HandsActionClass::Pay
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::Menu,
            role: "AXMenuItem",
            label: "Show Sidebar",
            menu_path: &["View", "Show Sidebar"],
            truncated: true,
            ..Default::default()
        }),
        HandsActionClass::Pay
    );
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::SetValue,
            role: "AXTextField",
            title: "Note",
            label: "Note",
            value_text: Some("send now\n"),
            truncated: true,
            ..Default::default()
        }),
        HandsActionClass::Pay
    );
    // Plain non-newline SetValue on a truncated AX walk also fails closed to Pay.
    assert_eq!(
        classify_hands_action(&HandsControlFacts {
            verb: HandsVerbKind::SetValue,
            role: "AXTextField",
            title: "Search",
            label: "Search",
            value_text: Some("plain query"),
            pay_context: false,
            truncated: true,
            ..Default::default()
        }),
        HandsActionClass::Pay
    );
}
