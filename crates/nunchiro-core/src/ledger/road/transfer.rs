//! Export validates content. Locate copies files unchanged, even when the plan is damaged.
use super::{BTreeMap, GATE, file, read, storage, store};
use std::path::{Path, PathBuf};

pub(crate) fn check_entry(rel: &str, bytes: &[u8]) -> Result<(), String> {
    let Some(name) = rel.strip_prefix("roads/") else {
        return Ok(());
    };
    let stem = name.strip_suffix(".json").ok_or("invalid road file name")?;
    let hash = stem.split('.').next().unwrap_or_default();
    if let Some(id) = stem.strip_prefix("finished-") {
        if !crate::ledger::redact::is_uuid(id) || super::decode_for(bytes, true)?.stages.len() != 1
        {
            return Err("invalid finished stage".into());
        }
    } else if hash.len() != 64
        || !hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err("invalid project road name".into());
    } else if stem == hash || stem == format!("{hash}.previous") {
        super::decode(bytes)?;
    } else {
        return Err("unknown road file".into());
    }
    Ok(())
}

pub(crate) fn check_bundle(
    files: &std::collections::BTreeMap<String, String>,
) -> Result<(), String> {
    for (rel, text) in files.iter().filter(|(k, _)| k.starts_with("roads/")) {
        check_entry(rel, text.as_bytes())?;
        let base = rel.split('.').next().unwrap_or_default();
        if !files.contains_key(&format!("{base}.json")) {
            return Err("missing active road, recovery required".into());
        }
    }
    Ok(())
}

// A transfer can fail because roads/ itself is read-only. Keep the notice outside it.
fn notice(source: &Path) -> PathBuf {
    source
        .parent()
        .unwrap()
        .with_file_name(source.file_name().unwrap())
        .with_extension("road-locate")
}

pub(super) fn clear_notice(source: &Path) -> Result<(), String> {
    let path = notice(source);
    if let Err(e) = std::fs::remove_file(&path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(format!("{}: {e}", path.display()));
    }
    Ok(())
}

pub(in crate::ledger) fn locate_error(home: &Path, place: &Path, clean: bool) -> Option<String> {
    let path = notice(&file(home, place));
    let meta = path.symlink_metadata().ok()?;
    if clean
        && place.is_dir()
        && let Ok(modified) = meta.modified()
        && let Ok(Some(start)) = crate::proc_id::look(std::process::id())
        && modified < std::time::UNIX_EPOCH + std::time::Duration::from_micros(start)
    {
        return None;
    }
    let bytes = store::read_regular(&path).ok()?;
    String::from_utf8(bytes).ok()
}

pub(crate) struct Moving {
    gate: std::sync::MutexGuard<'static, BTreeMap<PathBuf, String>>,
    source: PathBuf,
    target: PathBuf,
    displaced: Vec<(PathBuf, PathBuf)>,
    copies: Vec<(PathBuf, PathBuf, Option<Vec<u8>>)>,
    errors: Vec<String>,
}

impl Moving {
    pub(crate) fn begin(home: &Path, old: &Path, new: &Path) -> Self {
        let source = file(home, old);
        let mut mv = Self {
            gate: GATE.lock().unwrap_or_else(|e| e.into_inner()),
            source: source.clone(),
            target: file(home, new),
            displaced: vec![],
            copies: vec![],
            errors: vec![],
        };
        // In the database the plan goes with its project. The old files stay as they are. An error there stops the move at
        // its first change of the tasks.
        if old == new || !matches!(crate::database::of(home), Ok(None)) {
            return mv;
        }
        // Clear both names before installing either half, even if the incoming plan is absent.
        let dir = mv.target.parent().unwrap();
        if dir.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            for ext in ["json", "previous.json"] {
                let b = mv.target.with_extension(ext);
                if !b
                    .symlink_metadata()
                    .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                {
                    match storage::aside(&b) {
                        Ok(saved) => mv.displaced.push((b, saved)),
                        Err(e) => mv.errors.push(format!(
                            "{e}: {} to {}",
                            source.with_extension(ext).display(),
                            b.display()
                        )),
                    }
                }
            }
        }
        if mv.errors.is_empty() {
            for ext in ["json", "previous.json"] {
                let a = source.with_extension(ext);
                let b = mv.target.with_extension(ext);
                if let Err(e) = mv.copy(&a, &b) {
                    mv.errors
                        .push(format!("{e}: {} to {}", a.display(), b.display()));
                }
            }
        }
        mv
    }

    /// Locate may change the registered project only after both target names are safe.
    pub(crate) fn ready(self) -> Result<Self, String> {
        let Some(reason) = self.errors.first().cloned() else {
            return Ok(self);
        };
        Err(self.finish(false).err().unwrap_or(reason))
    }

    fn copy(&mut self, a: &Path, b: &Path) -> Result<(), String> {
        match read(a) {
            Ok(None) => Ok(()),
            Ok(Some(bytes)) => {
                let mut made = false;
                let result = store::write_new(b, &bytes, Some(&mut made));
                if made {
                    self.copies.push((a.into(), b.into(), Some(bytes)));
                }
                result
            }
            Err(_)
                if a.parent()
                    .unwrap()
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_dir())
                    && a.symlink_metadata().is_ok_and(|m| m.is_file()) =>
            {
                // An unreadable or oversized regular file can move without reading its contents.
                storage::transfer(a, b, true)?;
                self.copies.push((a.into(), b.into(), None));
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    pub(crate) fn finish(mut self, success: bool) -> Result<(), String> {
        use std::os::unix::fs::MetadataExt;
        let incomplete = success && !self.errors.is_empty();
        for (a, b, data) in self.copies {
            let path = if success { &a } else { &b };
            let same = match &data {
                Some(bytes) => [&a, &b]
                    .iter()
                    .all(|p| read(p).ok().flatten().as_ref() == Some(bytes)),
                None => a.symlink_metadata().is_ok_and(|x| {
                    x.is_file()
                        && b.symlink_metadata()
                            .is_ok_and(|y| x.dev() == y.dev() && x.ino() == y.ino())
                }),
            };
            if incomplete || !same || std::fs::remove_file(path).is_err() {
                self.errors.push(format!(
                    "Plan changed or copy kept: {} to {}",
                    a.display(),
                    b.display()
                ));
            }
        }
        if !success {
            for (b, saved) in self.displaced {
                if let Err(e) = storage::transfer(&saved, &b, false) {
                    self.errors.push(format!("{e}: restore {}", b.display()));
                }
            }
        } else {
            self.gate.remove(&self.target);
            for path in [&self.source, &self.target] {
                if let Err(e) = clear_notice(path) {
                    self.errors.push(e);
                }
            }
        }
        if self.errors.is_empty() {
            return Ok(());
        }
        let mut error = self.errors.join(". ");
        if success {
            error = format!("Project moved. {error}");
            self.gate.insert(self.target, error.clone());
        } else {
            error = format!("Project not moved. {error}");
            if let Err(e) = store::atomic_write(&notice(&self.source), error.as_bytes()) {
                error.push_str(&format!(". Could not save the warning: {e}"));
            }
        }
        Err(error)
    }
}
