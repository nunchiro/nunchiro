//! Debug-only live WKWebView selftest driven by `scripts/browser-selftest.py`.
use tauri::{
    AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl, webview::WebviewBuilder,
};

use super::{agent, back, forget, go, profile_clear, reload, remove_store, show, view};

const RECT: (f64, f64, f64, f64) = (0.0, 0.0, 400.0, 300.0);

fn wait(ms: u64) {
    std::thread::sleep(std::time::Duration::from_millis(ms));
}

fn step(r: Result<(), String>, what: &str) {
    if let Err(e) = r {
        eprintln!("selftest {what}: {e}");
    }
}

/// Opens a child webview configured with wry `incognito(true)` to verify non-persistent store isolation.
fn open_incognito(app: &AppHandle, label: &str, url: &str) -> Result<tauri::Webview, String> {
    let window = app.get_window("main").ok_or("The main window is gone")?;
    let start = view::normalize(url)?;
    let builder = WebviewBuilder::new(label, WebviewUrl::External(start))
        .incognito(true)
        .devtools(view::inspectable())
        .on_navigation(|u| view::allowed(u).is_ok());
    window
        .add_child(
            builder,
            LogicalPosition::new(RECT.0, RECT.1),
            LogicalSize::new(RECT.2, RECT.3),
        )
        .map_err(|e| e.to_string())
}

fn navigate(wv: &tauri::Webview, url: &str) -> Result<(), String> {
    wv.navigate(view::normalize(url)?)
        .map_err(|e| e.to_string())
}

/// Debug builds only: `NUNCHIRO_BROWSER_SELFTEST=<fixture base>` runs the isolation, IPC, forget and
/// non-persistent store checks of `scripts/browser-selftest.py` against real WKWebViews.
pub fn run(app: AppHandle) {
    let Ok(base) = std::env::var("NUNCHIRO_BROWSER_SELFTEST") else {
        return;
    };
    let phase = std::env::var("NUNCHIRO_BROWSER_SELFTEST_PHASE").unwrap_or_default();
    std::thread::spawn(move || {
        while app.get_window("main").is_none() {
            wait(200);
        }
        wait(2500);
        if phase == "restart" {
            run_restart(&app, &base);
        } else if run_profiles(&app, &base) {
            run_incognito_probe(&app, &base);
        }
        eprintln!("selftest done");
    });
}

fn run_profiles(app: &AppHandle, base: &str) -> bool {
    let patch = serde_json::json!({"features": {"browser.profiles": {
        "default": "st-a", "list": [{"id": "st-a", "name": "A"}, {"id": "st-b", "name": "B"}],
    }}});
    crate::core_call(serde_json::json!({"op": "quit_settings", "patch": patch}));
    if !view::Profiles::read().is_ok_and(|p| p.default == "st-a" && p.known("st-b")) {
        eprintln!("selftest profiles: the test profiles were not stored");
        return false;
    }
    for p in ["st-a", "st-b"] {
        step(remove_store(app, p), "clean start");
    }
    step(
        show(app, "A", &format!("{base}/probe?tag=A0"), RECT, None),
        "show A",
    );
    wait(1500);
    step(go(app, "A", &format!("{base}/set?v=secret")), "set A");
    wait(1500);
    step(go(app, "A", &format!("{base}/probe?tag=A1")), "probe A");
    wait(1500);
    step(
        show(app, "B", &format!("{base}/probe?tag=B0"), RECT, None),
        "show B",
    );
    wait(1500);
    step(
        show(
            app,
            "C",
            &format!("{base}/probe?tag=C0"),
            RECT,
            Some("st-b"),
        ),
        "show C",
    );
    wait(1500);
    step(forget(app, "A"), "forget A");
    wait(500);
    step(
        show(app, "A", &format!("{base}/probe?tag=A2"), RECT, None),
        "reopen A",
    );
    wait(1500);
    step(
        go(app, "A", "http://127.0.0.1:7788/")
            .map(|_| eprintln!("selftest: core port NOT refused"))
            .or(Ok(())),
        "core port",
    );
    run_nav_and_origin(app, base);
    step(profile_clear(app, "st-a"), "clear profile");
    wait(1000);
    step(go(app, "B", &format!("{base}/probe?tag=B1")), "probe B");
    wait(1500);
    for space in ["A", "B", "C", "N", "T"] {
        step(forget(app, space), "cleanup");
    }
    wait(500);
    for p in ["st-a", "st-b"] {
        step(remove_store(app, p), "cleanup");
    }
    true
}

fn run_nav_and_origin(app: &AppHandle, base: &str) {
    step(
        show(app, "N", &format!("{base}/probe?tag=N1"), RECT, None),
        "show N",
    );
    wait(1500);
    step(go(app, "N", &format!("{base}/probe?tag=N2")), "go N2");
    wait(1500);
    step(back(app, "N"), "back N");
    wait(1500);
    step(reload(app, "N"), "reload N");
    wait(1500);
    step(
        show(app, "T", &format!("{base}/probe?tag=T0"), RECT, None),
        "show T",
    );
    wait(3000);
    if go(app, "T", "http://tauri.localhost/probe?tag=T1").is_ok() {
        eprintln!("selftest: own origin NOT refused");
    }
    wait(3000);
    for tag in ["T2", "T3", "T4", "T5"] {
        step(go(app, "T", &format!("{base}/away?tag={tag}")), "away T");
        wait(3000);
    }
}

fn run_incognito_probe(app: &AppHandle, base: &str) {
    if std::env::var("NUNCHIRO_HOME").is_err() {
        eprintln!(
            "selftest incognito: NUNCHIRO_HOME must be set before touching the built-in store"
        );
        return;
    }
    step(remove_store(app, view::BUILT_IN), "clean you");
    let set_you = format!("{base}/set?v=owner-sentinel");
    step(
        show(app, agent::YOU, &set_you, RECT, Some(view::BUILT_IN)),
        "show you set",
    );
    wait(1500);
    step(
        go(app, agent::YOU, &format!("{base}/probe?tag=YOU1")),
        "probe you",
    );
    wait(1500);
    let s1 = match open_incognito(app, "st-incog-s1-1", &format!("{base}/probe?tag=S1_0")) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("selftest open S1: {e}");
            return;
        }
    };
    wait(1500);
    step(navigate(&s1, &format!("{base}/set?v=sealed-one")), "set S1");
    wait(1500);
    step(navigate(&s1, &format!("{base}/probe?tag=S1_1")), "probe S1");
    wait(1500);
    let s1_t2 = open_incognito(app, "st-incog-s1-2", &format!("{base}/probe?tag=S1_T2"));
    wait(1500);
    let s2 = open_incognito(app, "st-incog-s2-1", &format!("{base}/probe?tag=S2_0"));
    wait(1500);
    step(agent::close_view(&s1), "close S1");
    if let Ok(v) = s1_t2 {
        step(agent::close_view(&v), "close S1 tab 2");
    }
    if let Ok(v) = s2 {
        step(agent::close_view(&v), "close S2");
    }
    wait(500);
    if let Ok(s1_again) =
        open_incognito(app, "st-incog-s1-1", &format!("{base}/probe?tag=S1_CLOSE"))
    {
        wait(1500);
        step(
            navigate(&s1_again, &format!("{base}/set?v=sealed-pre")),
            "set S1 pre",
        );
        wait(1500);
        step(
            navigate(&s1_again, &format!("{base}/probe?tag=S1_PRE")),
            "probe S1 pre",
        );
        wait(1500);
        step(agent::close_view(&s1_again), "close S1 pre");
    }
    step(forget(app, agent::YOU), "forget you");
}

fn run_restart(app: &AppHandle, base: &str) {
    if std::env::var("NUNCHIRO_HOME").is_err() {
        eprintln!("selftest restart: NUNCHIRO_HOME must be set");
        return;
    }
    if let Ok(s1) = open_incognito(
        app,
        "st-incog-s1-1",
        &format!("{base}/probe?tag=S1_RESTART"),
    ) {
        wait(1500);
        step(agent::close_view(&s1), "close S1 restart");
    }
    step(
        show(
            app,
            agent::YOU,
            &format!("{base}/probe?tag=YOU_RESTART"),
            RECT,
            Some(view::BUILT_IN),
        ),
        "show you restart",
    );
    wait(1500);
    step(forget(app, agent::YOU), "forget you restart");
    wait(500);
    step(remove_store(app, view::BUILT_IN), "cleanup you store");
}
