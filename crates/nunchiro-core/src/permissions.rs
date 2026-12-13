//! Read-only macOS TCC warning probe for the main app and core daemon.
//!
//! `Nunchiro.app` and `nunchiro-core` must NEVER hold Accessibility, Automation, Calendar, or
//! Reminders TCC grants because child agent shells inherit grants from the responsible process.
//! Those grants belong exclusively to `Nunchiro Hands.app`. Every check here is strictly
//! read-only and never triggers a macOS permission prompt.
use serde::{Deserialize, Serialize};

/// Snapshot of forbidden macOS TCC grants held by the current process (`Nunchiro.app` / core).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MainAppTccGrants {
    pub accessibility: bool,
    pub automation_notes: bool,
    pub automation_system_events: bool,
    pub calendar: bool,
    pub reminders: bool,
}

/// Warning report surfaced to Settings > Permissions and `nunchiro life status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MainAppTccReport {
    pub warning: bool,
    pub held: Vec<String>,
    pub grants: MainAppTccGrants,
}

/// Pure evaluator mapping raw TCC grant booleans into a warning report.
pub fn evaluate_tcc_report(grants: MainAppTccGrants) -> MainAppTccReport {
    let mut held = Vec::new();
    if grants.accessibility {
        held.push("accessibility".into());
    }
    if grants.automation_notes {
        held.push("automation_notes".into());
    }
    if grants.automation_system_events {
        held.push("automation_system_events".into());
    }
    if grants.calendar {
        held.push("calendar".into());
    }
    if grants.reminders {
        held.push("reminders".into());
    }
    MainAppTccReport {
        warning: !held.is_empty(),
        held,
        grants,
    }
}

/// Performs read-only macOS TCC status checks for the current process without prompting.
pub fn probe_main_app_tcc() -> MainAppTccReport {
    evaluate_tcc_report(read_macos_grants())
}

#[cfg(target_os = "macos")]
fn read_macos_grants() -> MainAppTccGrants {
    MainAppTccGrants {
        accessibility: probe_accessibility(),
        automation_notes: probe_automation("com.apple.Notes"),
        automation_system_events: probe_automation("com.apple.systemevents"),
        calendar: probe_eventkit(0),
        reminders: probe_eventkit(1),
    }
}

#[cfg(not(target_os = "macos"))]
fn read_macos_grants() -> MainAppTccGrants {
    MainAppTccGrants::default()
}

#[cfg(target_os = "macos")]
mod macos_ffi {
    use std::ffi::{c_char, c_void};

    #[repr(C)]
    pub struct AeDesc {
        pub descriptor_type: u32,
        pub data_handle: *mut c_void,
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        pub fn AXIsProcessTrusted() -> u8;
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        pub fn AECreateDesc(
            type_code: u32,
            data_ptr: *const c_void,
            data_size: isize,
            result: *mut AeDesc,
        ) -> i16;
        pub fn AEDisposeDesc(desc: *mut AeDesc) -> i16;
        pub fn AEDeterminePermissionToAutomateTarget(
            target: *const AeDesc,
            event_class: u32,
            event_id: u32,
            ask_user_if_needed: u8,
        ) -> i32;
    }

    #[link(name = "EventKit", kind = "framework")]
    unsafe extern "C" {}

    #[link(name = "objc")]
    unsafe extern "C" {
        pub fn objc_getClass(name: *const c_char) -> *const c_void;
        pub fn sel_registerName(name: *const c_char) -> *const c_void;
        pub fn objc_msgSend();
    }
}

#[cfg(target_os = "macos")]
fn probe_accessibility() -> bool {
    // SAFETY: AXIsProcessTrusted takes no arguments and reads TCC status without prompting.
    unsafe { macos_ffi::AXIsProcessTrusted() != 0 }
}

#[cfg(target_os = "macos")]
fn probe_automation(bundle_id: &str) -> bool {
    const TYPE_APPLICATION_BUNDLE_ID: u32 = u32::from_be_bytes(*b"bund");
    const TYPE_WILDCARD: u32 = u32::from_be_bytes(*b"****");
    let mut desc = macos_ffi::AeDesc {
        descriptor_type: 0,
        data_handle: std::ptr::null_mut(),
    };
    let bytes = bundle_id.as_bytes();
    // SAFETY: `bytes` is valid for `bytes.len()` bytes; `desc` is disposed immediately after use.
    // `ask_user_if_needed` is 0 (false), so macOS never shows a prompt.
    unsafe {
        if macos_ffi::AECreateDesc(
            TYPE_APPLICATION_BUNDLE_ID,
            bytes.as_ptr().cast(),
            bytes.len() as isize,
            &mut desc,
        ) != 0
        {
            return false;
        }
        let status = macos_ffi::AEDeterminePermissionToAutomateTarget(
            &desc,
            TYPE_WILDCARD,
            TYPE_WILDCARD,
            0,
        );
        let _ = macos_ffi::AEDisposeDesc(&mut desc);
        status == 0
    }
}

#[cfg(target_os = "macos")]
fn probe_eventkit(entity_type: isize) -> bool {
    use std::ffi::c_void;
    // SAFETY: EventKit is linked; `+[EKEventStore authorizationStatusForEntityType:]` returns
    // an NSInteger without prompting (3 = FullAccess, 4 = WriteOnly).
    unsafe {
        let cls = macos_ffi::objc_getClass(c"EKEventStore".as_ptr());
        if cls.is_null() {
            return false;
        }
        let sel = macos_ffi::sel_registerName(c"authorizationStatusForEntityType:".as_ptr());
        if sel.is_null() {
            return false;
        }
        let msg_send: extern "C" fn(*const c_void, *const c_void, isize) -> isize =
            std::mem::transmute(macos_ffi::objc_msgSend as *const ());
        let status = msg_send(cls, sel, entity_type);
        status == 3 || status == 4
    }
}
