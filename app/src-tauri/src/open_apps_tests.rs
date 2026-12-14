use super::{
    MAX_APPS, MAX_TITLE_CHARS, MAX_WINDOWS_PER_APP, OpenApp, OpenAppsReply, OpenWindow, RawApp,
    RawWindow, build_open_apps, is_denied_app, list_open_apps, normalize_title,
};
use tauri::ipc::{CallbackFn, InvokeResponse};
use tauri::test::{INVOKE_KEY, MockRuntime, mock_builder, mock_context, noop_assets};
use tauri::webview::{InvokeRequest, WebviewBuilder};
use tauri::{App, LogicalPosition, LogicalSize, Manager, Webview, WebviewUrl};

fn raw_app(bundle_id: &str, name: &str, pid: i32, is_active: bool) -> RawApp {
    RawApp {
        bundle_id: bundle_id.into(),
        name: name.into(),
        pid,
        is_active,
        icon_data_url: None,
    }
}

fn raw_win(owner_pid: i32, window_id: u64, layer: i32, title: Option<&str>) -> RawWindow {
    RawWindow {
        owner_pid,
        window_id,
        layer,
        title: title.map(str::to_owned),
    }
}

#[test]
fn denylist_excludes_nunchiro_hands_credential_and_system_apps() {
    let self_pid = 4242;
    let denied = [
        ("dev.nunchiro.app", "Nunchiro", 10),
        ("dev.nunchiro.app.rc", "Nunchiro RC", 11),
        ("dev.nunchiro.app.hands", "Nunchiro Hands", 12),
        ("dev.nunchiro.app.rc.hands", "Nunchiro RC Hands", 13),
        ("dev.nunchiro.hands", "Nunchiro Hands", 14),
        ("dev.nunchiro.hands.helper", "Helper", 15),
        ("com.apple.Passwords", "Passwords", 16),
        ("com.apple.keychainaccess", "Keychain Access", 17),
        ("com.1password.1password", "1Password", 18),
        ("com.agilebits.onepassword7", "1Password 7", 19),
        ("com.bitwarden.desktop", "Bitwarden", 20),
        ("org.keepassxc.keepassxc", "KeePassXC", 21),
        ("com.dashlane.Dashlane", "Dashlane", 22),
        ("com.lastpass.LastPass", "LastPass", 23),
        ("in.sinew.Enpass-Desktop", "Enpass", 24),
        ("me.proton.pass.electron", "Proton Pass", 25),
        (
            "com.keepersecurity.passwordmanager",
            "Keeper Password Manager",
            26,
        ),
        ("com.nordsec.nordpass", "NordPass", 27),
        ("com.siber.roboform", "RoboForm", 28),
        ("com.markmcguill.strongbox", "Strongbox", 29),
        ("com.hicknhacksoftware.macpass", "MacPass", 30),
        ("com.keepassium.macos", "KeePassium", 31),
        ("com.apple.SecurityAgent", "SecurityAgent", 32),
        ("com.apple.CoreServicesUIAgent", "CoreServicesUIAgent", 33),
        (
            "com.apple.UserNotificationCenter",
            "UserNotificationCenter",
            34,
        ),
        ("com.apple.loginwindow", "loginwindow", 35),
        ("com.apple.systemuiserver", "SystemUIServer", 36),
        ("com.apple.systempreferences", "System Settings", 37),
        ("com.example.allowed", "Allowed", self_pid),
        ("com.example.blank", "   ", 38),
        ("", "1Password", 39),
    ];
    for (bid, name, pid) in denied {
        assert!(
            is_denied_app(bid, name, pid, self_pid),
            "expected denied: {bid} / {name} / {pid}"
        );
    }

    let allowed = [
        ("com.brave.Browser", "Brave Browser", 100),
        ("com.apple.finder", "Finder", 101),
        ("com.microsoft.VSCode", "Visual Studio Code", 102),
    ];
    for (bid, name, pid) in allowed {
        assert!(
            !is_denied_app(bid, name, pid, self_pid),
            "expected allowed: {bid} / {name}"
        );
    }
}

#[test]
fn groups_windows_filters_non_normal_layers_empty_titles_dedups_and_caps() {
    let apps = vec![
        raw_app("com.brave.Browser", "Brave Browser", 200, false),
        raw_app("com.apple.finder", "Finder", 201, true),
        raw_app("com.apple.Passwords", "Passwords", 202, false),
    ];
    let mut windows = vec![
        // Empty, whitespace, and non-zero layer windows are dropped.
        raw_win(200, 1, 0, None),
        raw_win(200, 2, 0, Some("   \t\n  ")),
        raw_win(200, 3, 25, Some("Status bar overlay")),
        // Duplicate window_id and duplicate normalized title are dropped.
        raw_win(200, 10, 0, Some("Nunchiro   PR #518\n· GitHub")),
        raw_win(200, 10, 0, Some("Duplicate id")),
        raw_win(200, 11, 0, Some("Nunchiro PR #518 · GitHub")),
        // Denied app window must never appear.
        raw_win(202, 20, 0, Some("Secret Vault")),
    ];
    for i in 0..(MAX_WINDOWS_PER_APP + 5) {
        windows.push(raw_win(200, 100 + i as u64, 0, Some(&format!("Tab {i}"))));
    }

    let got = build_open_apps(apps, windows, 999);
    assert_eq!(got.len(), 2);
    // Active app (Finder) sorts first, even with zero titled windows (graceful no-TCC case).
    assert_eq!(got[0].name, "Finder");
    assert!(got[0].windows.is_empty());

    assert_eq!(got[1].name, "Brave Browser");
    assert_eq!(got[1].windows.len(), MAX_WINDOWS_PER_APP);
    assert_eq!(
        got[1].windows[0],
        OpenWindow {
            window_id: 10,
            title: "Nunchiro PR #518 · GitHub".into(),
        }
    );
    assert_eq!(got[1].windows[1].title, "Tab 0");
}

#[test]
fn deterministic_sorting_and_app_cap() {
    let mut apps: Vec<RawApp> = (0..(MAX_APPS + 6))
        .map(|i| {
            raw_app(
                &format!("com.example.app{i:02}"),
                &format!("App {:02}", MAX_APPS + 6 - i),
                1000 + i as i32,
                i == MAX_APPS + 3, // active app
            )
        })
        .collect();
    // Duplicate pid should be ignored.
    apps.push(raw_app("com.example.dup", "AAA Duplicate", 1000, false));

    let got = build_open_apps(apps, Vec::new(), 1);
    assert_eq!(got.len(), MAX_APPS);
    // Active app is pinned first.
    assert_eq!(
        got[0].bundle_id,
        format!("com.example.app{:02}", MAX_APPS + 3)
    );
    // Remaining apps are strictly sorted alphabetically (case-insensitive).
    for pair in got[1..].windows(2) {
        assert!(
            pair[0].name.to_ascii_lowercase() <= pair[1].name.to_ascii_lowercase(),
            "not sorted: {} vs {}",
            pair[0].name,
            pair[1].name
        );
    }
}

#[test]
fn merges_duplicate_running_copies_of_same_bundle_id() {
    let apps = vec![
        raw_app("com.apple.finder", "Finder", 301, false),
        raw_app("com.brave.Browser", "Brave Browser", 302, false),
        raw_app("com.brave.browser", "Brave Browser", 303, true),
    ];
    let mut windows = vec![
        raw_win(302, 10, 0, Some("Docs")),
        raw_win(302, 11, 0, Some("PR #518")),
        // Duplicate window_id and duplicate title across the second instance must be deduped.
        raw_win(303, 10, 0, Some("Other title with same id")),
        raw_win(303, 12, 0, Some("Docs")),
        raw_win(303, 13, 0, Some("Settings")),
    ];
    for i in 0..(MAX_WINDOWS_PER_APP + 3) {
        windows.push(raw_win(303, 200 + i as u64, 0, Some(&format!("Extra {i}"))));
    }

    let got = build_open_apps(apps, windows, 999);
    assert_eq!(got.len(), 2);
    // Active flag from the second instance pins the merged Brave Browser entry first.
    assert_eq!(got[0].bundle_id, "com.brave.Browser");
    assert_eq!(got[0].windows.len(), MAX_WINDOWS_PER_APP);
    assert_eq!(got[0].windows[0].title, "Docs");
    assert_eq!(got[0].windows[1].title, "PR #518");
    assert_eq!(got[0].windows[2].title, "Settings");
    assert_eq!(got[1].bundle_id, "com.apple.finder");
}

#[test]
fn normalize_title_truncates_cleanly_at_char_boundary() {
    let long = "가".repeat(MAX_TITLE_CHARS + 25);
    let out = normalize_title(&long).expect("non-empty");
    assert_eq!(out.chars().count(), MAX_TITLE_CHARS);
    assert!(out.ends_with('…'));
    assert_eq!(normalize_title("   \n\t "), None);
}

#[test]
fn serialization_uses_camel_case_wire_contract() {
    let reply = OpenAppsReply {
        apps: vec![OpenApp {
            bundle_id: "com.brave.Browser".into(),
            name: "Brave Browser".into(),
            icon_data_url: None,
            windows: vec![OpenWindow {
                window_id: 7,
                title: "Docs".into(),
            }],
        }],
    };
    let json = serde_json::to_value(&reply).unwrap();
    assert_eq!(json["apps"][0]["bundleId"], "com.brave.Browser");
    assert_eq!(json["apps"][0]["windows"][0]["windowId"], 7);
    assert!(json["apps"][0].get("iconDataUrl").is_none());
    assert!(json["apps"][0].get("pid").is_none());
}

fn ipc_app() -> App<MockRuntime> {
    let app = mock_builder()
        .invoke_handler(tauri::generate_handler![list_open_apps])
        .build(mock_context(noop_assets()))
        .unwrap();
    tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
        .build()
        .unwrap();
    let url = "http://127.0.0.1/".parse().unwrap();
    app.get_window("main")
        .unwrap()
        .add_child(
            WebviewBuilder::new("browser-1", WebviewUrl::External(url)),
            LogicalPosition::new(0.0, 0.0),
            LogicalSize::new(200.0, 200.0),
        )
        .unwrap();
    app
}

fn invoke_list(webview: Webview<MockRuntime>) -> Result<(), String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    webview.on_message(
        InvokeRequest {
            cmd: "list_open_apps".into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: "tauri://localhost".parse().unwrap(),
            body: serde_json::json!({}).into(),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.into(),
        },
        Box::new(move |_, _, response, _, _| {
            let _ = tx.send(match response {
                InvokeResponse::Ok(_) => Ok(()),
                InvokeResponse::Err(e) => Err(e.0.to_string()),
            });
        }),
    );
    rx.recv().unwrap()
}

/// Note: on macOS, invoking `list_open_apps` on `main` executes read-only `NSWorkspace` /
/// `CGWindowListCopyWindowInfo` calls on the host desktop (zero TCC prompts; window titles
/// degrade cleanly to empty lists without Screen Recording).
#[test]
fn list_open_apps_command_rejects_child_webview_and_allows_main() {
    let app = ipc_app();
    let main = app.get_webview("main").unwrap();
    let child = app.get_webview("browser-1").unwrap();

    assert!(invoke_list(child).is_err());
    assert!(invoke_list(main).is_ok());
}
