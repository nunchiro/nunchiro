use std::path::{Path, PathBuf};

thread_local! {
    pub(crate) static FAIL_WRITE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn check(path: &Path) -> Result<(), String> {
    if FAIL_WRITE.with_borrow(|p| p.as_deref() == Some(path)) {
        FAIL_WRITE.set(None);
        return Err("test write refused".into());
    }
    Ok(())
}
