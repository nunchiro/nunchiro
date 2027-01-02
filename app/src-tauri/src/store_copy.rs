//! The press that puts the last copy of the task database back, for the window of a core that refused to start. The CLI
//! decides: it offers a copy only when the database itself is refused, and it replaces no database that opens.
use crate::{cli_install::main_only, core_command, core_generation, core_start_turn, redact};
use std::path::{Path, PathBuf};

/// What `nunchiro store offer` says: null when the database opens, a copy, or a fixed word why there is none.
#[tauri::command(async)]
pub(crate) fn store_offer<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
) -> Result<serde_json::Value, String> {
    main_only(&webview)?;
    offer_at(&crate::home(), crate::own_cli().as_deref(), log)
}
/// Puts back the copy that the user saw and pressed, never "the newest". The page then asks for a core as at each start.
#[tauri::command(async)]
pub(crate) fn store_restore<R: tauri::Runtime>(
    webview: tauri::Webview<R>,
    number: u64,
) -> Result<(), String> {
    main_only(&webview)?;
    restore_at(&crate::home(), crate::own_cli().as_deref(), log, number)
}

/// The reason goes only to the local log.
fn log(why: &str) {
    crate::rc_update::log_line(&redact(why, core_generation().as_deref()));
}

pub(crate) fn offer_at(
    home: &Result<PathBuf, String>,
    own: Option<&Path>,
    log: impl Fn(&str),
) -> Result<serde_json::Value, String> {
    let said = store(home, own, log, &["offer"])?;
    serde_json::from_slice(&said).map_err(|_| "failed".into())
}
pub(crate) fn restore_at(
    home: &Result<PathBuf, String>,
    own: Option<&Path>,
    log: impl Fn(&str),
    number: u64,
) -> Result<(), String> {
    store(home, own, log, &["restore", &number.to_string()]).map(drop)
}
/// `nunchiro store …` with this app's CLI, never beside a start of the core.
fn store(
    home: &Result<PathBuf, String>,
    own: Option<&Path>,
    log: impl Fn(&str),
    args: &[&str],
) -> Result<Vec<u8>, String> {
    let failed = |why: &str| {
        log(why);
        Err("failed".to_string())
    };
    if let Some(why) = crate::refusal(home, own) {
        return failed(&why);
    }
    let _turn = core_start_turn();
    let mut cli = core_command(home.as_deref().ok(), |key| std::env::var_os(key));
    match cli.arg("store").args(args).output() {
        Ok(out) if out.status.success() => Ok(out.stdout),
        Ok(out) => failed(&format!(
            "nunchiro store {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        Err(e) => failed(&format!("cannot run the nunchiro CLI: {e}")),
    }
}
