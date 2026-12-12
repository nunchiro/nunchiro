use super::super::{SubjectKind, grant_setup, hash, setup_name};
use super::load;

/// Grants written at the same moment (an install's grant beside the owner's) all stay: no read-modify-write of
/// `approvals.json` drops another's grant.
#[test]
fn concurrent_grants_are_all_kept() {
    let home = std::env::temp_dir().join(format!(
        "nunchiro-approvals-rmw-{}-{}",
        std::process::id(),
        crate::store::new_id().unwrap()
    ));
    std::fs::create_dir_all(&home).unwrap();
    let projects: Vec<_> = (0..24)
        .map(|n| std::path::PathBuf::from(format!("/tmp/rmw-{n}")))
        .collect();
    let start = std::sync::Barrier::new(projects.len());
    std::thread::scope(|s| {
        for p in &projects {
            let (home, start) = (&home, &start);
            s.spawn(move || {
                start.wait();
                grant_setup(home, p, p, "make", &hash::text("make")).unwrap();
            });
        }
    });
    let stored = load(&home).unwrap();
    let lost: Vec<_> = projects
        .iter()
        .filter(|p| stored.find(SubjectKind::Setup, &setup_name(p)).is_none())
        .collect();
    assert!(lost.is_empty(), "grants lost: {lost:?}");
    let _ = std::fs::remove_dir_all(&home);
}
