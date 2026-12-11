//! A path an agent named, made relative to the session folder: the shared check for artifact cards and turn files.
use std::path::{Component, Path};

/// `path` relative to `root`, joined by `/`, after `.` and `..` are resolved lexically; a relative `path` is read
/// from `root`. None for the root itself, a climb above `root`, a part that is not UTF-8, or an existing link whose
/// target is outside `root`. A `..` right after a link is refused too: the OS resolves it against the link's target,
/// not the lexical parent. Links are only read (`symlink_metadata`, `canonicalize`), never written through.
pub(crate) fn inside(root: &Path, path: &Path) -> Option<String> {
    let real_root = std::fs::canonicalize(root).ok();
    let rel = if path.is_absolute() {
        // The agent may name the canonical folder (`/private/var/..` for `/var/..` on macOS).
        path.strip_prefix(root)
            .ok()
            .or_else(|| path.strip_prefix(real_root.as_deref()?).ok())?
    } else {
        path
    };
    let mut at = root.to_path_buf();
    // Each kept part and whether it is a link.
    let mut parts: Vec<(&str, bool)> = vec![];
    for c in rel.components() {
        match c {
            Component::Normal(s) => {
                let s = s.to_str()?;
                at.push(s);
                let link = at
                    .symlink_metadata()
                    .is_ok_and(|m| m.file_type().is_symlink());
                if link {
                    let target = std::fs::canonicalize(&at).ok()?;
                    if !target.starts_with(real_root.as_deref()?) {
                        return None;
                    }
                }
                parts.push((s, link));
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.pop()?.1 {
                    return None;
                }
                at.pop();
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!parts.is_empty()).then(|| parts.iter().map(|(s, _)| *s).collect::<Vec<_>>().join("/"))
}
