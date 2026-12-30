//! Safe bot exporter: writes declarative `bot.toml` and `SOUL.md` (plus optional owner-only memory)
//! into a new or empty folder via `openat(O_CREAT | O_EXCL | O_NOFOLLOW)`, never overwriting or
//! following symlinks.
use super::{
    BotSpec, GrantsSpec, Manifest, NeedsSpec, ReachSpec, SeatHint, TemplateGroup, WebSpec,
    import::{GROUP_FILE, GroupFile, sanitize_key},
};
use crate::caps::{Reach, WebReach};
use crate::grants::Caller;
use crate::store;
use crate::team::{Team, Teammate, grants as bot_grants, groups, mask_secrets, reach as bot_reach};
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

const EXPORT_OUTSIDE_PROJECT: &str = "export directory must be inside the session project";

/// Result of exporting a bot's declarative files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportResult {
    pub bot_id: String,
    pub name: String,
    pub out_dir: PathBuf,
    pub files: Vec<String>,
}

struct DirStream(*mut libc::DIR);

impl Drop for DirStream {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                libc::closedir(self.0);
            }
        }
    }
}

fn open_dir_nofollow(parent: Option<&OwnedFd>, name: &CStr) -> io::Result<OwnedFd> {
    let flags =
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC;
    let fd = unsafe {
        match parent {
            Some(dir) => libc::openat(dir.as_raw_fd(), name.as_ptr(), flags),
            None => libc::open(name.as_ptr(), flags),
        }
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn check_dir_empty(dir_fd: &OwnedFd) -> Result<(), String> {
    let dup_fd = unsafe { libc::fcntl(dir_fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
    if dup_fd < 0 {
        return Err(format!(
            "export directory unreadable: {}",
            io::Error::last_os_error()
        ));
    }
    let raw = unsafe { libc::fdopendir(dup_fd) };
    if raw.is_null() {
        let err = io::Error::last_os_error();
        unsafe {
            libc::close(dup_fd);
        }
        return Err(format!("export directory unreadable: {err}"));
    }
    let stream = DirStream(raw);
    loop {
        let ent = unsafe { libc::readdir(stream.0) };
        if ent.is_null() {
            break;
        }
        let cname = unsafe { CStr::from_ptr((*ent).d_name.as_ptr()) };
        if cname.to_bytes() != b"." && cname.to_bytes() != b".." {
            return Err("export directory must be empty".into());
        }
    }
    Ok(())
}

fn write_exclusive(dir_fd: &OwnedFd, name: &str, bytes: &[u8]) -> Result<(), String> {
    let cname = CString::new(name).map_err(|_| format!("invalid export filename: {name}"))?;
    let flags = libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let fd = unsafe { libc::openat(dir_fd.as_raw_fd(), cname.as_ptr(), flags, 0o600) };
    if fd < 0 {
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::AlreadyExists {
            return Err(format!("export refuses to overwrite existing file: {name}"));
        }
        return Err(format!("failed to write {name}: {err}"));
    }
    let mut file = File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    file.write_all(bytes)
        .map_err(|e| format!("failed to write {name}: {e}"))
}

fn lexical_clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn resolve_out_dir(
    home: &Path,
    out_dir: &Path,
    caller: Option<&Caller>,
) -> Result<PathBuf, String> {
    if out_dir.as_os_str().is_empty() {
        return Err("export directory is required".into());
    }
    let leaf = match out_dir.components().next_back() {
        Some(Component::Normal(name)) => name.to_os_string(),
        _ => return Err("export directory must name a folder".into()),
    };
    if let Some(c) = caller {
        let canon_proj =
            fs::canonicalize(&c.project).map_err(|_| EXPORT_OUTSIDE_PROJECT.to_string())?;
        let proj_clean = lexical_clean(&c.project);
        let canon_home = fs::canonicalize(home).unwrap_or_else(|_| lexical_clean(home));
        let home_clean = lexical_clean(home);
        let candidate = if out_dir.is_relative() {
            lexical_clean(&canon_proj.join(out_dir))
        } else {
            lexical_clean(out_dir)
        };
        let in_proj = candidate.starts_with(&proj_clean) || candidate.starts_with(&canon_proj);
        let in_home = candidate.starts_with(&home_clean) || candidate.starts_with(&canon_home);
        if !in_proj || in_home {
            return Err(EXPORT_OUTSIDE_PROJECT.into());
        }
        let parent = candidate
            .parent()
            .ok_or_else(|| EXPORT_OUTSIDE_PROJECT.to_string())?;
        let canon_parent =
            fs::canonicalize(parent).map_err(|_| EXPORT_OUTSIDE_PROJECT.to_string())?;
        if !canon_parent.starts_with(&canon_proj) || canon_parent.starts_with(&canon_home) {
            return Err(EXPORT_OUTSIDE_PROJECT.into());
        }
        return Ok(canon_parent.join(leaf));
    }
    match fs::symlink_metadata(out_dir) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err("export directory cannot be a symlink".into());
        }
        Ok(meta) if !meta.is_dir() => return Err("export path is not a directory".into()),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("export directory unreadable: {e}")),
    }
    let parent = match out_dir.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let canon_parent = fs::canonicalize(parent)
        .map_err(|_| "export parent directory does not exist".to_string())?;
    Ok(canon_parent.join(leaf))
}

fn prepare_empty_dir(resolved: &Path) -> Result<OwnedFd, String> {
    match fs::symlink_metadata(resolved) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err("export directory cannot be a symlink".into());
        }
        Ok(meta) if !meta.is_dir() => return Err("export path is not a directory".into()),
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(resolved)
                .map_err(|err| format!("failed to create export directory: {err}"))?;
        }
        Err(e) => return Err(format!("export directory unreadable: {e}")),
    }
    let cpath = CString::new(resolved.as_os_str().as_bytes())
        .map_err(|_| "export directory invalid path".to_string())?;
    let dir_fd = match open_dir_nofollow(None, &cpath) {
        Ok(fd) => fd,
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            return Err("export directory cannot be a symlink".into());
        }
        Err(e) => return Err(format!("export directory unreadable: {e}")),
    };
    check_dir_empty(&dir_fd)?;
    Ok(dir_fd)
}

fn find_bot(team: &Team, query: &str) -> Result<Teammate, String> {
    let q = query.trim();
    if q.is_empty() {
        return Err("bot id or name is required".into());
    }
    let list = team.list()?;
    if let Some(exact) = list.iter().find(|t| t.id == q) {
        return Ok(exact.clone());
    }
    let matches: Vec<_> = list
        .into_iter()
        .filter(|t| t.name.eq_ignore_ascii_case(q))
        .collect();
    match matches.len() {
        0 => Err(format!("unknown bot: {q}")),
        1 => Ok(matches.into_iter().next().unwrap()),
        _ => Err(format!("multiple bots match {q}; pass the bot id")),
    }
}

fn reach_to_spec(reach: Reach) -> ReachSpec {
    ReachSpec {
        private: reach.private,
        web: match reach.web {
            WebReach::None => WebSpec::None,
            WebReach::Sealed => WebSpec::Sealed,
            WebReach::Named(_) => WebSpec::Named,
        },
        hands: reach.hands,
    }
}

fn build_manifest(home: &Path, mate: &Teammate, group: Option<TemplateGroup>) -> Manifest {
    let seat = match (mate.lead, &mate.project) {
        (true, Some(_)) => SeatHint::Lead,
        (true, None) => SeatHint::Chief,
        (false, _) => SeatHint::None,
    };
    // A bot from before the groups has none: a guess, as before.
    let group = group.unwrap_or(if mate.project.is_some() {
        TemplateGroup::Code
    } else {
        TemplateGroup::Work
    });
    let reach = bot_reach::load(home, &mate.id)
        .ok()
        .flatten()
        .map(reach_to_spec)
        .unwrap_or_default();
    let grants = bot_grants::load(home, &mate.id)
        .ok()
        .flatten()
        .map(GrantsSpec::from_bot_grants)
        .unwrap_or_default();
    Manifest {
        bot: BotSpec {
            key: sanitize_key(&mate.name),
            group,
            starts_in_project: false,
            name: mate.name.clone(),
            job: mate.job.clone(),
            description: String::new(),
            seat,
            level: mate.level,
            soul: "soul.md".into(),
            reach,
        },
        routines: Vec::new(),
        triggers: Vec::new(),
        skills: Vec::new(),
        grants,
        needs: NeedsSpec::default(),
    }
}

fn export_memory_files(
    team: &Team,
    bot_id: &str,
    dir_fd: &OwnedFd,
    written: &mut Vec<String>,
) -> Result<(), String> {
    let mem = team.bot_memory(bot_id)?;
    let index_text = match store::read_regular(&mem.index()) {
        Ok(bytes) => mask_secrets(&String::from_utf8_lossy(&bytes)).0,
        Err(e) if e.kind() == io::ErrorKind::NotFound => mem.read(None)?,
        Err(e) => return Err(format!("MEMORY.md unreadable: {e}")),
    };
    write_exclusive(dir_fd, "MEMORY.md", index_text.as_bytes())?;
    written.push("MEMORY.md".into());

    let topics = mem.topics();
    if topics.is_empty() {
        return Ok(());
    }
    let cmem = CString::new("memory").expect("static dir name");
    let rc = unsafe { libc::mkdirat(dir_fd.as_raw_fd(), cmem.as_ptr(), 0o700) };
    if rc < 0 {
        return Err(format!(
            "failed to create memory folder: {}",
            io::Error::last_os_error()
        ));
    }
    let mem_fd = open_dir_nofollow(Some(dir_fd), &cmem)
        .map_err(|e| format!("failed to open memory folder: {e}"))?;
    for (filename, _) in topics {
        let text = mem.read(Some(&filename))?;
        write_exclusive(&mem_fd, &filename, text.as_bytes())?;
        written.push(format!("memory/{filename}"));
    }
    Ok(())
}

/// Exports `bot` (`bot.toml` and `SOUL.md`, plus memory when `with_memory` and `caller.is_none()`)
/// into `out_dir`.
pub(crate) fn export_bot(
    home: &Path,
    bot: &str,
    out_dir: &Path,
    with_memory: bool,
    caller: Option<&Caller>,
) -> Result<ExportResult, String> {
    if with_memory && caller.is_some() {
        return Err("only the owner on this Mac may export bot memory".into());
    }
    let team = Team::open(home);
    let mate = find_bot(&team, bot)?;
    let (group, own) = groups::exported(home, &mate.id);
    let manifest = build_manifest(home, &mate, group);
    let group_file = (group.is_some() || own.is_some()).then_some(GroupFile {
        v: 1,
        group: manifest.bot.group,
        own,
    });
    let toml_text = toml::to_string_pretty(&manifest)
        .map_err(|e| format!("failed to serialize bot.toml: {e}"))?;
    let soul_text = team.soul_text(&mate.id)?;

    let resolved = resolve_out_dir(home, out_dir, caller)?;
    let dir_fd = prepare_empty_dir(&resolved)?;

    let mut files = Vec::new();
    write_exclusive(&dir_fd, "bot.toml", toml_text.as_bytes())?;
    files.push("bot.toml".into());
    write_exclusive(&dir_fd, "SOUL.md", soul_text.as_bytes())?;
    files.push("SOUL.md".into());
    if let Some(file) = group_file {
        let bytes = serde_json::to_vec(&file).map_err(|e| e.to_string())?;
        write_exclusive(&dir_fd, GROUP_FILE, &bytes)?;
        files.push(GROUP_FILE.into());
    }
    if with_memory {
        export_memory_files(&team, &mate.id, &dir_fd, &mut files)?;
    }
    files.sort();
    Ok(ExportResult {
        bot_id: mate.id,
        name: mate.name,
        out_dir: resolved,
        files,
    })
}
