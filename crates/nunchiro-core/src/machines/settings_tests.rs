use super::settings::{unwrap_destination, validate_inner};
use crate::api::{LifetimePatch, Request};
use std::{collections::BTreeMap, path::Path};

/// The window's copies of its shortcuts and its hint letters are read by the user's other Mac and written by its own
/// window alone.
#[test]
fn another_mac_cannot_write_window_bindings_through_machine_settings() {
    for key in ["window.bindings", "window.hints"] {
        let write = LifetimePatch {
            features: Some(BTreeMap::from([(key.to_string(), serde_json::json!({}))])),
            ..Default::default()
        };
        let compare = LifetimePatch {
            expected: Some(BTreeMap::from([(key.to_string(), None)])),
            ..Default::default()
        };
        // The refusal by name: another error, such as one for the folder, must not pass for it.
        let refusal =
            format!("setting key \"{key}\" is local-only or not allowed on a remote machine");
        for patch in [write, compare] {
            let inner = Request::QuitSettings { patch };
            assert_eq!(validate_inner(&inner).unwrap_err(), refusal);
            let there = unwrap_destination(Path::new("/nonexistent"), true, inner);
            assert_eq!(there.unwrap_err(), refusal);
        }
    }
    let read = Request::QuitSettings {
        patch: LifetimePatch::default(),
    };
    assert!(!validate_inner(&read).unwrap());
}
