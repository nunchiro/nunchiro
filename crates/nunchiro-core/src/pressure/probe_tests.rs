use super::*;

#[test]
fn unknown_reading_allows() {
    for who in [Who::Owner, Who::Window, Who::Session] {
        assert_eq!(allowed(None, who, false), Ok(()));
    }
    assert_eq!(
        crate::governor::slots_for(12, crate::probe::MemoryLevel::Unknown),
        2
    );
    assert_eq!(
        crate::governor::slots_for(12, crate::probe::MemoryLevel::Normal),
        2
    );
    assert_eq!(
        crate::governor::slots_for(12, crate::probe::MemoryLevel::Warn),
        1
    );
}

#[test]
fn the_real_reading_is_a_known_level() {
    let level = crate::probe::raw_memory_level();
    assert!(matches!(level, Some(1 | 2 | 4)), "{level:?}");
    assert!(
        free().is_some_and(|f| (0..=100).contains(&f)),
        "{:?}",
        free()
    );
}

#[test]
fn a_warning_with_plenty_free_is_no_hold() {
    assert_eq!(crate::probe::settled(2, Some(45)), 1);
    assert_eq!(
        crate::probe::settled(2, Some(crate::probe::WARNING_FREE)),
        1
    );
    assert_eq!(
        crate::probe::settled(2, Some(crate::probe::WARNING_FREE - 1)),
        2
    );
    assert_eq!(
        crate::probe::settled(2, None),
        2,
        "free not known: the warning stands"
    );
    assert_eq!(crate::probe::settled(4, Some(90)), 4);
    assert_eq!(crate::probe::settled(1, Some(5)), 1);
}
