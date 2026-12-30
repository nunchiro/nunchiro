//! Validation shared by the command-line skill selectors.
pub fn skill_names(csv: &str) -> Result<Vec<String>, String> {
    csv.split(',')
        .map(|word| {
            let name = word.trim();
            if !nunchiro_core::library::is_valid_skill_name(name) {
                return Err("skill_scope_invalid: invalid skill name".into());
            }
            Ok(name.into())
        })
        .collect()
}
#[test]
fn only_scoped_names() {
    assert_eq!(skill_names("docs, review").unwrap(), ["docs", "review"]);
    for invalid in ["", "..", "one,", "nunchiro", "Orchestration", "artifacts"] {
        assert!(skill_names(invalid).is_err());
    }
}
