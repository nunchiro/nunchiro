//! RAII and process-exit cleanup guards for per-test directories under `<worktree>/.scratch/`.
//! Shared by unit tests (`src/`) and integration tests (`tests/`).
use std::{
    ffi::OsStr,
    fs,
    ops::Deref,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

/// A child directory inside `<worktree>/.scratch/` removed automatically when dropped (including on panic unwind).
#[must_use = "ScratchDir removes its directory on drop; bind it to a local variable"]
#[derive(Debug)]
pub struct ScratchDir(Option<PathBuf>);

impl ScratchDir {
    /// Creates a unique canonical child directory `<worktree>/.scratch/<tag>-<pid>-<seq>`.
    #[allow(dead_code)]
    pub fn new(tag: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        assert!(
            !tag.is_empty() && !tag.contains(['/', '\\']) && !tag.contains(".."),
            "invalid scratch tag: {tag:?}"
        );
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.scratch");
        let leaf = format!(
            "{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = root.join(leaf);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let canonical = fs::canonicalize(&dir).unwrap();
        let root_canonical = fs::canonicalize(&root).unwrap();
        assert_eq!(
            canonical.parent(),
            Some(root_canonical.as_path()),
            "scratch dir must be a direct child of .scratch"
        );
        Self(Some(canonical))
    }

    /// Disarms scoped `Drop` and removes this specific child directory when the test process exits
    /// (for `Once`/`OnceLock`-cached directories shared across tests in one process).
    #[allow(dead_code)]
    pub fn remove_on_exit(mut self) -> PathBuf {
        let dir = self.0.take().expect("active scratch dir");
        register_exit_cleanup(dir.clone());
        dir
    }
}

impl Deref for ScratchDir {
    type Target = Path;

    fn deref(&self) -> &Path {
        self.0.as_deref().expect("active scratch dir")
    }
}

impl AsRef<Path> for ScratchDir {
    fn as_ref(&self) -> &Path {
        self
    }
}

impl AsRef<OsStr> for ScratchDir {
    fn as_ref(&self) -> &OsStr {
        self.as_os_str()
    }
}

impl serde::Serialize for ScratchDir {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(serializer)
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        if let Some(dir) = self.0.take() {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}

#[allow(dead_code)]
fn register_exit_cleanup(dir: PathBuf) {
    static DIRS: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
    extern "C" fn remove_registered() {
        if let Some(dirs) = DIRS.get()
            && let Ok(mut guard) = dirs.lock()
        {
            for dir in guard.drain(..) {
                let _ = fs::remove_dir_all(&dir);
            }
        }
    }
    let dirs = DIRS.get_or_init(|| {
        assert_eq!(unsafe { libc::atexit(remove_registered) }, 0);
        Mutex::new(Vec::new())
    });
    dirs.lock().unwrap_or_else(|e| e.into_inner()).push(dir);
}
