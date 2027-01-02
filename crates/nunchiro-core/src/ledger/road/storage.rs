//! One recovery path under the road gate. Never follow a damaged entry.
use super::{Road, decode, read, store};
use std::path::Path;

pub(super) fn transfer(from: &Path, to: &Path, link: bool) -> Result<(), String> {
    use std::ffi::CString;
    let name = |p: &Path| CString::new(p.as_os_str().as_encoded_bytes()).map_err(|e| e.to_string());
    let (a, b) = (name(from)?, name(to)?);
    // SAFETY: both strings live through the call. No replacement, including for a link or folder.
    let rc = unsafe {
        if link {
            libc::linkat(libc::AT_FDCWD, a.as_ptr(), libc::AT_FDCWD, b.as_ptr(), 0)
        } else {
            libc::renamex_np(a.as_ptr(), b.as_ptr(), libc::RENAME_EXCL)
        }
    };
    if rc != 0 {
        return Err(format!(
            "{}: {}",
            from.display(),
            std::io::Error::last_os_error()
        ));
    }
    std::fs::File::open(to.parent().unwrap())
        .and_then(|f| f.sync_all())
        .map_err(|e| e.to_string())
}

// Never read through a link. Identify entries outside the bounded reader for rechecking.
fn opaque(path: &Path) -> Option<(u64, u64, i64, i64)> {
    use std::os::unix::fs::MetadataExt;
    if !path.parent()?.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let m = path.symlink_metadata().ok()?;
    (!m.is_file()
        || m.len() > store::READ_MAX
        || store::open_regular(path)
            .is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied))
    .then(|| (m.dev(), m.ino(), m.ctime(), m.ctime_nsec()))
}

#[derive(serde::Deserialize)]
struct Header {
    v: u64,
}

pub(super) fn aside(p: &Path) -> Result<std::path::PathBuf, String> {
    let dst = p.with_extension(format!("json.v1.{}.aside", store::new_id()?));
    transfer(p, &dst, false)?;
    Ok(dst)
}

/// Read-only inspection under `road::GATE`: never mutates files; fails closed on `.aside`,
/// corrupt/unsupported files, or a missing primary when `previous.json` exists.
pub(super) fn inspect_read_only(path: &Path) -> Result<Option<Road>, String> {
    let dir = path.parent().unwrap();
    let prefix = path.file_stem().unwrap().to_string_lossy();
    if dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(prefix.as_ref()) && name.ends_with(".aside") {
                return Err("project road has damaged plan files (.aside); repair before taking or releasing tasks".into());
            }
        }
    }
    let copy = path.with_extension("previous.json");
    let mut primary = None;
    let mut has_prev = false;
    for (i, p) in [path, copy.as_path()].into_iter().enumerate() {
        if opaque(p).is_some() {
            return Err(format!(
                "project road file {} is unreadable, damaged or unsupported",
                p.display()
            ));
        }
        let Some(bytes) = read(p)? else { continue };
        match decode(&bytes) {
            Ok(r) if i == 0 => primary = Some(r),
            Ok(_) => has_prev = true,
            Err(_) => {
                return Err(format!(
                    "project road file {} is unreadable, damaged or unsupported",
                    p.display()
                ));
            }
        }
    }
    if primary.is_none() && has_prev {
        return Err(
            "project road primary file is missing while recovery copy exists; repair first".into(),
        );
    }
    Ok(primary)
}

pub(super) fn open(
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<Option<(Vec<u8>, Road)>, String> {
    let dir = path.parent().unwrap();
    let prefix = path.file_stem().unwrap().to_string_lossy();
    if dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        && let Ok(entries) = std::fs::read_dir(dir)
    {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(prefix.as_ref()) && name.ends_with(".aside") {
                warnings.push(format!("Plan file set aside at {}", entry.path().display()));
            }
        }
    }
    // Preflight the pair before setting either aside. A newer version freezes both.
    let copy = path.with_extension("previous.json");
    let mut valid = [None, None];
    let mut damaged = vec![];
    for (i, p) in [path, copy.as_path()].into_iter().enumerate() {
        let stamp = opaque(p);
        let bytes = if stamp.is_some() {
            Vec::new()
        } else {
            let Some(bytes) = read(p)? else { continue };
            bytes
        };
        if let Ok(r) = decode(&bytes) {
            valid[i] = Some((bytes, r));
            continue;
        }
        if let Ok(h) = serde_json::from_slice::<Header>(&bytes)
            && h.v > 1
        {
            return Err(format!(
                "Unsupported road version {} at {}, read only",
                h.v,
                p.display()
            ));
        }
        damaged.push((p, stamp, bytes));
    }
    let repairing = !damaged.is_empty();
    for (p, stamp, bytes) in damaged {
        if opaque(p) != stamp || stamp.is_none() && read(p)?.as_ref() != Some(&bytes) {
            return Err("plan changed, read it again".into());
        }
        let warning = format!("Damaged {} kept at {}", p.display(), aside(p)?.display());
        eprintln!("{warning}");
        warnings.push(warning);
    }
    match valid {
        [None, None] => {
            if !warnings.is_empty() {
                let warning = "No readable plan remains. Start a new plan.";
                if repairing {
                    eprintln!("{}: {warning}", path.display());
                }
                warnings.push(warning.into());
            }
            Ok(None)
        }
        [Some(active), Some(_)] => Ok(Some(active)),
        [active, previous] => {
            let (src, dest) = if active.is_some() {
                (path, copy.as_path())
            } else {
                (copy.as_path(), path)
            };
            let (original, mut road) = active.or(previous).unwrap();
            let mut restored = None;
            if dest == path {
                // The user may have placed any of these since this copy was made.
                for card in road.stages.iter_mut().flat_map(|s| &mut s.cards) {
                    if matches!(card.by.as_deref(), None | Some("lead")) {
                        card.by = Some("recovered".into());
                    }
                }
                restored = Some(super::encode(&road)?);
            }
            if read(src)?.as_ref() != Some(&original) {
                return Err("plan changed, read it again".into());
            }
            let bytes = restored.unwrap_or(original);
            let made = store::write_new(dest, &bytes, Some(&mut false));
            crate::machines::roads::touch();
            made?;
            if dest == path {
                warnings.push(
                    "Restored an earlier plan. Only you can move the recovered cards.".into(),
                );
            }
            Ok(Some((bytes, road)))
        }
    }
}
