use super::*;

#[test]
fn settled_matches_pressure_and_governor_rule() {
    assert_eq!(settled(2, Some(45)), 1);
    assert_eq!(settled(2, Some(WARNING_FREE)), 1);
    assert_eq!(settled(2, Some(WARNING_FREE - 1)), 2);
    assert_eq!(settled(2, None), 2);
    assert_eq!(settled(4, Some(90)), 4);
    assert_eq!(settled(1, Some(5)), 1);
}

#[test]
fn linux_psi_and_meminfo_parsers_handle_valid_and_missing_readings() {
    let psi_ok = "some avg10=0.00 avg60=0.00 avg300=0.00 total=0\nfull avg10=0.00 avg60=0.00 avg300=0.00 total=0\n";
    assert_eq!(parse_linux_psi(psi_ok), Some(1));
    let psi_warn = "some avg10=25.00 avg60=10.00 avg300=5.00 total=100\nfull avg10=1.00 avg60=0.00 avg300=0.00 total=0\n";
    assert_eq!(parse_linux_psi(psi_warn), Some(2));
    let psi_crit = "some avg10=50.00 avg60=30.00 avg300=10.00 total=100\nfull avg10=25.00 avg60=10.00 avg300=10.00 total=100\n";
    assert_eq!(parse_linux_psi(psi_crit), Some(4));
    assert_eq!(parse_linux_psi(""), None);

    let mem =
        "MemTotal:       16000000 kB\nMemFree:         2000000 kB\nMemAvailable:    8000000 kB\n";
    assert_eq!(parse_linux_meminfo_free_pct(mem), Some(50));
    assert_eq!(parse_linux_meminfo_free_pct("bad"), None);
}

#[test]
fn pmset_parser_extracts_battery_and_ignores_desktops() {
    let laptop = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=123)\t64%; discharging; 3:12 remaining present: true\n";
    assert_eq!(
        parse_pmset_batt(laptop, Some(true)),
        Some(PowerReading {
            source: "battery".into(),
            pct: Some(64),
            low_power: Some(true),
        })
    );
    assert_eq!(
        parse_pmset_batt(laptop, None),
        Some(PowerReading {
            source: "battery".into(),
            pct: Some(64),
            low_power: None,
        })
    );
    let desktop = "Now drawing from 'AC Power'\n";
    assert_eq!(parse_pmset_batt(desktop, Some(false)), None);
    assert_eq!(
        parse_pmset_low_power("Currently in use:\n lowpowermode         1\n"),
        Some(true)
    );
    assert_eq!(
        parse_pmset_low_power("Currently in use:\n lowpowermode         0\n"),
        Some(false)
    );
    assert_eq!(parse_pmset_low_power("Currently in use:\n sleep 0\n"), None);
}

#[test]
fn macos_machine_form_detects_modern_mac_laptop_by_battery() {
    let batt = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=123)\t64%; discharging; 3:12 remaining present: true\n";
    let ac_only = "Now drawing from 'AC Power'\n";
    let low_power_on = "System-wide power settings:\n lowpowermode         1\n";
    assert_eq!(macos_machine_form(Some("Mac16,10"), Some(batt)), "laptop");
    assert_eq!(
        macos_form_and_power(Some("Mac16,10"), Some(batt), Some(low_power_on)),
        (
            "laptop",
            Some(PowerReading {
                source: "battery".into(),
                pct: Some(64),
                low_power: Some(true),
            })
        )
    );
    assert_eq!(
        macos_form_and_power(Some("Mac16,10"), Some(batt), None),
        (
            "laptop",
            Some(PowerReading {
                source: "battery".into(),
                pct: Some(64),
                low_power: None,
            })
        )
    );
    assert_eq!(
        macos_form_and_power(Some("Mac16,10"), Some(ac_only), Some(low_power_on)),
        ("desktop", None)
    );
}

#[test]
fn resolve_local_machine_name_prefers_computer_name_with_sanitized_fallbacks() {
    assert_eq!(
        resolve_local_machine_name(
            Some("  Studio Mac mini \n"),
            Some("studio-mac-mini"),
            Some("studio.local")
        ),
        Some("Studio Mac mini".into())
    );
    assert_eq!(
        resolve_local_machine_name(
            Some("   \u{200B}\n"),
            Some("work-laptop.local"),
            Some("fallback.local")
        ),
        Some("work-laptop".into())
    );
    assert_eq!(
        resolve_local_machine_name(None, None, Some("dev-box.local\n")),
        Some("dev-box".into())
    );
    assert_eq!(
        resolve_local_machine_name(Some("unknown"), Some(""), Some("unknown")),
        None
    );
    let over: String = "a".repeat(120);
    let sanitized = sanitize_machine_name(&over, false).unwrap();
    assert_eq!(sanitized.chars().count(), 80);
}
