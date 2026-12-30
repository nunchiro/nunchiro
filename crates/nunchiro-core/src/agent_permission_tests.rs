use super::{chosen_acp, starting_acp_choice};
use crate::api::PermissionChoice;
use serde_json::json;

#[test]
fn a_non_object_is_no_gemini_choice() {
    for value in [json!(null), json!("own"), json!(false), json!(1), json!([])] {
        assert_eq!(chosen_acp(Some(&value), "antigravity"), None);
        assert_eq!(
            starting_acp_choice(Some(&value), "antigravity"),
            PermissionChoice::Auto
        );
    }
    let own = json!({"acp:antigravity": "own"});
    assert_eq!(
        chosen_acp(Some(&own), "antigravity"),
        Some(PermissionChoice::Own)
    );
}
