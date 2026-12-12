use super::*;

#[test]
fn classify_reports_unchecked_truncated_and_plain_ascii_notes() {
    let (state, path, hits, trunc, note) = classify(None, Some("github.com/org/app"), None, false);
    assert_eq!(
        (state, path, hits, trunc, note),
        ("unchecked", None, vec![], false, None)
    );

    let trunc_probe = Ok(folder_probe::ProbeResult {
        matches: BTreeMap::new(),
        dirs_scanned: 2000,
        truncated: true,
    });
    let (state, _, _, trunc, note) =
        classify(None, Some("github.com/org/app"), Some(&trunc_probe), true);
    assert_eq!(state, "truncated");
    assert!(trunc);
    assert!(note.as_deref().is_some_and(|n| !n.contains('\u{2014}')));

    let mut single_matches = BTreeMap::new();
    single_matches.insert(
        "github.com/org/app".into(),
        vec![PathBuf::from("/remote/app")],
    );
    let one_probe = Ok(folder_probe::ProbeResult {
        matches: single_matches,
        dirs_scanned: 1,
        truncated: false,
    });
    let (state, path, _, _, note) =
        classify(None, Some("github.com/org/app"), Some(&one_probe), true);
    assert_eq!(state, "found");
    assert_eq!(path, Some(PathBuf::from("/remote/app")));
    assert!(note.as_deref().is_some_and(|n| !n.contains('\u{2014}')));

    let mut multi_matches = BTreeMap::new();
    multi_matches.insert(
        "github.com/org/app".into(),
        vec![PathBuf::from("/remote/a"), PathBuf::from("/remote/b")],
    );
    let multi_probe = Ok(folder_probe::ProbeResult {
        matches: multi_matches,
        dirs_scanned: 2,
        truncated: false,
    });
    let (state, _, hits, _, note) =
        classify(None, Some("github.com/org/app"), Some(&multi_probe), true);
    assert_eq!(state, "several");
    assert_eq!(hits.len(), 2);
    assert!(note.as_deref().is_some_and(|n| !n.contains('\u{2014}')));
}
