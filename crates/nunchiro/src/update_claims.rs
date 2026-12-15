//! Ticket 1082, security round 3: the update claims and the safe small reads, shared by the CLI (`update.rs`) and the
//! app (`rc_update.rs`, included with #[path]), so both read, claim and run subprocesses the same way. Std, libc and
//! sha2 only.
//!
//! A claim says which home may install into an installed bundle. Only the app window writes one, for its own bundle
//! and home, when it starts (`rc_update::start`): the CLI and `serve` never do, because an agent may run the CLI with
//! any environment and start a core under a home it controls, where it is that core's owner. The folder is one fixed
//! place per account, from the passwd home, which no variable moves.
use std::{
    fs,
    io::Read,
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

/// A regular file of at most `cap` bytes, opened first (never following a link, never blocking on a FIFO), then
/// checked and read through that one descriptor, so the file cannot be swapped between the check and the read.
pub fn read_small(path: &Path, cap: u64) -> Option<Vec<u8>> {
    let file = open_regular(path, cap).ok()?;
    let mut bytes = Vec::new();
    file.take(cap + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= cap).then_some(bytes)
}

/// `path` opened with O_NOFOLLOW | O_NONBLOCK, then judged on the open descriptor: a regular file of at most `cap`.
pub fn open_regular(path: &Path, cap: u64) -> Result<fs::File, String> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let meta = file.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > cap {
        return Err(format!(
            "refused: {} is not a regular file of at most {cap} bytes",
            path.display()
        ));
    }
    Ok(file)
}

/// Owned by this user and writable by nobody else, and not a link.
pub fn private(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("refused: {} is a symlink", path.display()));
    }
    // Safety: getuid cannot fail.
    if meta.uid() != unsafe { libc::getuid() } {
        return Err(format!("refused: {} is not owned by you", path.display()));
    }
    if meta.permissions().mode() & 0o022 != 0 {
        return Err(format!(
            "refused: {} is writable by group or others",
            path.display()
        ));
    }
    Ok(())
}

/// The claims folder of the account whose passwd home is `user_home`.
pub fn claims(user_home: &Path) -> PathBuf {
    user_home.join("Library/Application Support/Nunchiro/update-claims")
}

/// One file per bundle, named by the sha256 of its canonical path.
pub fn claim_file(claims: &Path, bundle: &Path) -> PathBuf {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(bundle.as_os_str().as_encoded_bytes());
    claims.join(
        digest
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>(),
    )
}

/// The first home to claim `bundle` keeps it (`Ok(false)`: a home holds it already). Only the app window calls this.
#[allow(dead_code)] // the CLI never claims (only its tests call this); the app does
pub fn claim(claims: &Path, bundle: &Path, home: &Path) -> Result<bool, String> {
    use std::io::Write as _;
    let home = fs::canonicalize(home).map_err(|e| format!("{}: {e}", home.display()))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(claims)
        .map_err(|e| format!("{}: {e}", claims.display()))?;
    private(claims)?;
    let path = claim_file(claims, bundle);
    // create_new (O_EXCL) neither follows a link there nor replaces a claim.
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
    {
        Ok(mut f) => f
            .write_all(home.as_os_str().as_encoded_bytes())
            .map(|()| true)
            .map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The home that claimed `bundle`, read only from a private claims folder.
pub fn claimant(claims: &Path, bundle: &Path) -> Option<PathBuf> {
    private(claims).ok()?;
    let bytes = read_small(&claim_file(claims, bundle), 4096)?;
    Some(PathBuf::from(String::from_utf8(bytes).ok()?))
}

/// The most of each output stream a limited run keeps, and (`Output::KeepBounded`) the most a child may write to
/// any file.
pub const OUTPUT_CAP: u64 = 64 * 1024;

/// What happens to a child's stdout and stderr.
#[allow(dead_code)] // the CLI only discards; the app keeps its own CLI's answer
pub enum Output {
    /// /dev/null: nothing is kept and nothing can grow. The CLI's ditto, codesign and the candidate's serve update.
    Discard,
    /// Two unlinked files, and the child may write no file past `OUTPUT_CAP` (the soft RLIMIT_FSIZE): the app's
    /// `update status`, whose one JSON line is the answer; its git children raise the soft limit for main's fetch.
    KeepBounded,
    /// Two unlinked files with no size limit, read to `OUTPUT_CAP`: only the app's `update install`, whose stderr is
    /// the plain reason the owner reads. The writer is the installed app's own CLI, not a candidate; it cannot be
    /// limited by RLIMIT_FSIZE, which would stop its ditto copying the bundle; its group is killed when it ends.
    Keep,
}

/// How a limited run ended: its exit status and at most `OUTPUT_CAP` bytes of each kept stream.
#[allow(dead_code)] // the CLI reads only the status
pub struct Ran {
    pub status: std::process::ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Security rounds 6 and 7: runs `cmd` with no pipe (nothing can block on a held pipe) in a process group of its own.
/// Only the direct child is waited for, against `time` and `watch` (checked every 100 ms). Its whole group is killed
/// on a timeout, on a `watch` failure, and also as soon as the direct child has ended (seen with WNOWAIT, so the
/// group's number cannot be reused before the kill), so no background process it left keeps running or writing. A
/// Nunchiro core started by the child is not in that group (it starts with a group of its own and its output on
/// /dev/null), so the kill never ends it.
pub fn run_limited(
    cmd: &mut std::process::Command,
    scratch: &Path,
    time: Option<std::time::Duration>,
    output: Output,
    mut watch: impl FnMut() -> Result<(), String>,
) -> Result<Ran, String> {
    use std::io::{Seek, SeekFrom};
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    let files = match output {
        Output::Discard => None,
        Output::Keep | Output::KeepBounded => Some((unlinked(scratch)?, unlinked(scratch)?)),
    };
    let clone = |f: &fs::File| f.try_clone().map(Stdio::from).map_err(|e| e.to_string());
    let (out, err) = match &files {
        None => (Stdio::null(), Stdio::null()),
        Some((o, e)) => (clone(o)?, clone(e)?),
    };
    cmd.stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .process_group(0);
    if matches!(output, Output::KeepBounded) {
        // Safety: getrlimit and setrlimit are async-signal-safe and touch no memory of the parent.
        unsafe {
            cmd.pre_exec(|| {
                let mut cap = libc::rlimit {
                    rlim_cur: 0,
                    rlim_max: 0,
                };
                if libc::getrlimit(libc::RLIMIT_FSIZE, &mut cap) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                // The soft limit only: the child is the app's own CLI, and its status check raises it for git alone.
                cap.rlim_cur = cap.rlim_max.min(OUTPUT_CAP as libc::rlim_t);
                if libc::setrlimit(libc::RLIMIT_FSIZE, &cap) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            })
        };
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let group = child.id() as libc::pid_t;
    // Safety: kill has no memory effects; a negative pid names the child's own group.
    let kill_group = || unsafe { libc::kill(-group, libc::SIGKILL) };
    let until = time.map(|t| std::time::Instant::now() + t);
    loop {
        if ended(group) {
            break;
        }
        let why = match (until, watch()) {
            (Some(u), _) if std::time::Instant::now() >= u => Some(format!(
                "did not end within {} s",
                time.unwrap_or_default().as_secs()
            )),
            (_, Err(why)) => Some(why),
            _ => None,
        };
        if let Some(why) = why {
            kill_group();
            let _ = child.wait();
            return Err(why);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    kill_group(); // what it left behind; the child itself is a zombie until the wait below
    let status = child.wait().map_err(|e| e.to_string())?;
    let read = |f: &fs::File| {
        let mut f = f;
        let mut bytes = Vec::new();
        let _ = f.seek(SeekFrom::Start(0));
        let _ = f.take(OUTPUT_CAP).read_to_end(&mut bytes);
        bytes
    };
    Ok(match files {
        None => Ran {
            status,
            stdout: vec![],
            stderr: vec![],
        },
        Some((o, e)) => Ran {
            status,
            stdout: read(&o),
            stderr: read(&e),
        },
    })
}

/// Whether `pid` has ended, without reaping it (WNOWAIT), so its number stays taken until `wait`.
fn ended(pid: libc::pid_t) -> bool {
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // Safety: info is a valid, zeroed siginfo_t that waitid fills.
    let r = unsafe {
        libc::waitid(
            libc::P_PID,
            pid as libc::id_t,
            &mut info,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    r != 0 || info.si_pid != 0
}

/// A new file in `dir` (private, never a link), unlinked at once: only the descriptors keep it.
fn unlinked(dir: &Path) -> Result<fs::File, String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = dir.join(format!(".run-{}-{n}", std::process::id()));
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let _ = fs::remove_file(&path);
    Ok(file)
}

/// The one bundle name whose CLI binary may own `~/.local/bin/nunchiro`.
const CLI_BUNDLE_APP: &str = "Nunchiro.app";

/// Classification of what currently sits at `~/.local/bin/nunchiro` against a target bundle CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)] // variants read across the CLI and app crates
pub enum CliBinState {
    NotInstalled,
    Installed,
    Stale,
    OldCopy,
    Conflict,
}

/// Inspection result for `~/.local/bin/nunchiro`.
#[derive(Debug, Clone)]
#[allow(dead_code)] // fields read across the CLI and app crates
pub struct CliBinCheck {
    pub state: CliBinState,
    pub link: PathBuf,
    pub target: Option<PathBuf>,
    pub current: Option<PathBuf>,
    pub old: Option<(u64, u64)>,
}

/// `<…>/Nunchiro.app/Contents/MacOS/nunchiro`, by name only (a link to a removed copy still counts).
pub fn in_nunchiro_bundle(p: &Path) -> bool {
    let tail: Vec<_> = p
        .components()
        .rev()
        .take(4)
        .map(|c| c.as_os_str())
        .collect();
    tail == ["nunchiro", "MacOS", "Contents", CLI_BUNDLE_APP]
}

fn is_build_bundle(p: &Path) -> bool {
    p.ancestors()
        .nth(4)
        .is_some_and(|parent| parent.ends_with("bundle/macos"))
}

/// The (device, inode) of `p` when it is a regular file whose first 16 MiB hold `NUNCHIRO_HOME`.
/// Opened without following links and without blocking (a FIFO never hangs), verified on the fd.
fn old_cli_copy_id(p: &Path) -> Option<(u64, u64)> {
    const MARK: &[u8] = b"NUNCHIRO_HOME";
    let f = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC)
        .open(p)
        .ok()?;
    let m = f.metadata().ok()?;
    if !m.is_file() {
        return None;
    }
    let mut head = Vec::new();
    f.take(16 << 20).read_to_end(&mut head).ok()?;
    head.windows(MARK.len())
        .any(|w| w == MARK)
        .then_some((m.dev(), m.ino()))
}

/// Inspects `~/.local/bin/nunchiro` against `target` (`None` outside an installed `Nunchiro.app`).
pub fn inspect_cli_bin(home: &Path, target: Option<&Path>) -> CliBinCheck {
    let bin = home.join(".local/bin");
    let link = bin.join("nunchiro");
    let target = target.filter(|t| in_nunchiro_bundle(t) && !is_build_bundle(t) && t.is_file());
    let current = fs::symlink_metadata(&link).ok().map(|m| {
        m.file_type()
            .is_symlink()
            .then(|| fs::read_link(&link).ok().map(|t| bin.join(t)))
            .flatten()
    });
    let old = current
        .as_ref()
        .is_some_and(Option::is_none)
        .then(|| old_cli_copy_id(&link))
        .flatten();
    let state = match &current {
        None => CliBinState::NotInstalled,
        Some(Some(c)) if target.is_some_and(|t| t == c) && c.is_file() => CliBinState::Installed,
        Some(Some(c)) if in_nunchiro_bundle(c) => CliBinState::Stale,
        Some(None) if old.is_some() => CliBinState::OldCopy,
        Some(_) => CliBinState::Conflict,
    };
    CliBinCheck {
        state,
        link,
        target: target.map(Path::to_path_buf),
        current: current.flatten(),
        old,
    }
}

fn cvt_libc(r: libc::c_int) -> std::io::Result<libc::c_int> {
    if r < 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

fn open_dir_nofollow(
    at: libc::c_int,
    name: &std::ffi::CStr,
) -> std::io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    let fd = cvt_libc(unsafe { libc::openat(at, name.as_ptr(), flags) })?;
    Ok(unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
}

/// Opens `~/.local/bin` step by step from `home` with `O_NOFOLLOW | O_DIRECTORY`, creating missing
/// levels with `mkdirat`, refusing any symlinked `.local` or `.local/bin`.
pub fn open_local_bin(home: &Path) -> Result<std::os::fd::OwnedFd, String> {
    use std::ffi::{CString, OsStr};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    let c = CString::new(home.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;
    let mut fd = cvt_libc(unsafe { libc::open(c.as_ptr(), flags) })
        .map(|fd| unsafe { std::os::fd::OwnedFd::from_raw_fd(fd) })
        .map_err(|e| format!("cannot read {}: {e}", home.display()))?;
    let mut dir = home.to_path_buf();
    for part in [c".local", c"bin"] {
        dir.push(OsStr::from_bytes(part.to_bytes()));
        let mut open = open_dir_nofollow(fd.as_raw_fd(), part);
        if open
            .as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            match cvt_libc(unsafe { libc::mkdirat(fd.as_raw_fd(), part.as_ptr(), 0o777) }) {
                Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
                    return Err(format!("cannot make {}: {e}", dir.display()));
                }
                _ => open = open_dir_nofollow(fd.as_raw_fd(), part),
            }
        }
        fd = open.map_err(|e| match fs::symlink_metadata(&dir) {
            Ok(m) if m.file_type().is_symlink() => format!(
                "{} is a link; Nunchiro installs only into a real folder",
                dir.display()
            ),
            Ok(m) if !m.is_dir() => format!("{} is not a folder", dir.display()),
            _ => format!("cannot read {}: {e}", dir.display()),
        })?;
    }
    Ok(fd)
}

fn read_link_at_fd(dir: libc::c_int, name: &std::ffi::CStr) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut buf = vec![0u8; libc::PATH_MAX as usize];
    let n = unsafe { libc::readlinkat(dir, name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
    buf.truncate(usize::try_from(n).ok()?);
    Some(PathBuf::from(std::ffi::OsString::from_vec(buf)))
}

/// Unpredictable temporary symlink name inside `~/.local/bin`.
pub fn temp_link_name() -> String {
    use std::hash::{BuildHasher, RandomState};
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!(".nunchiro-link-{:016x}", RandomState::new().hash_one(nanos))
}

fn put_old_copy(
    fd: libc::c_int,
    to: &std::ffi::CStr,
    old: Option<(u64, u64)>,
) -> std::io::Result<()> {
    const NAME: &std::ffi::CStr = c"nunchiro";
    const OLD: &std::ffi::CStr = c"nunchiro.old";
    let mv = |from: &std::ffi::CStr, dst: &std::ffi::CStr| {
        cvt_libc(unsafe {
            libc::renameatx_np(fd, from.as_ptr(), fd, dst.as_ptr(), libc::RENAME_EXCL)
        })
    };
    mv(NAME, OLD).map_err(|e| match e.raw_os_error() {
        Some(libc::EEXIST) => std::io::Error::other(
            "~/.local/bin/nunchiro.old is already there; move it, then Install again",
        ),
        _ => e,
    })?;
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    let regular =
        cvt_libc(unsafe { libc::fstatat(fd, OLD.as_ptr(), &mut st, libc::AT_SYMLINK_NOFOLLOW) })
            .is_ok_and(|_| {
                st.st_mode & libc::S_IFMT == libc::S_IFREG
                    && Some((st.st_dev as u64, st.st_ino)) == old
            });
    let linked = if regular {
        cvt_libc(unsafe { libc::symlinkat(to.as_ptr(), fd, NAME.as_ptr()) }).map(drop)
    } else {
        Err(std::io::Error::other(
            "something else appeared at ~/.local/bin/nunchiro; nothing was changed",
        ))
    };
    if linked.is_err() {
        let _ = mv(OLD, NAME);
    }
    linked
}

fn put_stale_link(fd: libc::c_int, to: &std::ffi::CStr, target: &Path) -> std::io::Result<()> {
    const NAME: &std::ffi::CStr = c"nunchiro";
    let tmp = std::ffi::CString::new(temp_link_name())?;
    cvt_libc(unsafe { libc::symlinkat(to.as_ptr(), fd, tmp.as_ptr()) })?;
    let swap = || {
        cvt_libc(unsafe {
            libc::renameatx_np(fd, tmp.as_ptr(), fd, NAME.as_ptr(), libc::RENAME_SWAP)
        })
    };
    let drop_ours = || {
        if read_link_at_fd(fd, &tmp).as_deref() == Some(target) {
            unsafe { libc::unlinkat(fd, tmp.as_ptr(), 0) };
        }
    };
    if let Err(e) = swap() {
        drop_ours();
        return Err(match e.raw_os_error() {
            Some(libc::ENOTSUP) => std::io::Error::other(
                "this volume cannot swap links safely; remove the old ~/.local/bin/nunchiro and Install again",
            ),
            _ => e,
        });
    }
    if read_link_at_fd(fd, &tmp).is_some_and(|t| in_nunchiro_bundle(&t)) {
        cvt_libc(unsafe { libc::unlinkat(fd, tmp.as_ptr(), 0) })?;
        return Ok(());
    }
    swap().map_err(|e| {
        std::io::Error::other(format!(
            "something else appeared at ~/.local/bin/nunchiro and could not be put back ({e}); it is now ~/.local/bin/{}",
            tmp.to_string_lossy()
        ))
    })?;
    drop_ours();
    Err(std::io::Error::other(
        "something else appeared at ~/.local/bin/nunchiro; nothing was changed",
    ))
}

/// Atomically writes or replaces `nunchiro` inside an already-opened `~/.local/bin` directory fd.
pub fn put_cli_bin(
    dir: &std::os::fd::OwnedFd,
    target: &Path,
    state: CliBinState,
    old: Option<(u64, u64)>,
) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    const NAME: &std::ffi::CStr = c"nunchiro";
    let fd = dir.as_raw_fd();
    let to = std::ffi::CString::new(target.as_os_str().as_bytes())?;
    match state {
        CliBinState::NotInstalled => {
            cvt_libc(unsafe { libc::symlinkat(to.as_ptr(), fd, NAME.as_ptr()) }).map(drop)
        }
        CliBinState::OldCopy => put_old_copy(fd, &to, old),
        CliBinState::Stale => put_stale_link(fd, &to, target),
        CliBinState::Installed | CliBinState::Conflict => Ok(()),
    }
}

/// Explicit CLI install: links `~/.local/bin/nunchiro` when missing, stale, or an old Nunchiro copy.
/// Never clobbers an unrelated file (`Conflict`).
#[allow(dead_code)] // called from the app's explicit Install command
pub fn install_cli_bin(home: &Path, target: Option<&Path>) -> Result<CliBinCheck, String> {
    let now = inspect_cli_bin(home, target);
    let (Some(target), CliBinState::NotInstalled | CliBinState::Stale | CliBinState::OldCopy) =
        (&now.target, now.state)
    else {
        return Ok(now);
    };
    let dir = open_local_bin(home)?;
    put_cli_bin(&dir, target, now.state, now.old)
        .map_err(|e| format!("cannot link {}: {e}", now.link.display()))?;
    Ok(inspect_cli_bin(home, Some(target)))
}

/// Automatic CLI sync on app update or launch: refreshes `~/.local/bin/nunchiro` ONLY when an
/// existing stale Nunchiro symlink or old copied Nunchiro binary is present there. Never creates a
/// new symlink when `NotInstalled` and never clobbers an unrelated user file (`Conflict`).
pub fn sync_cli_bin(home: &Path, target: Option<&Path>) -> Result<CliBinCheck, String> {
    let now = inspect_cli_bin(home, target);
    let (Some(target), CliBinState::Stale | CliBinState::OldCopy) = (&now.target, now.state) else {
        return Ok(now);
    };
    let dir = open_local_bin(home)?;
    put_cli_bin(&dir, target, now.state, now.old)
        .map_err(|e| format!("cannot link {}: {e}", now.link.display()))?;
    Ok(inspect_cli_bin(home, Some(target)))
}
