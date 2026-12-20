//! Amendment 1 / C1 (§1.4): bounded macOS Seatbelt read-only checkout profile for read-only seats.
//!
//! Denies `file-write*` on the canonical checkout path and canonical `.git` / common git directories
//! (including git worktrees whose `.git` dir sits outside the worktree) while preserving writes to
//! `/tmp`, `CARGO_TARGET_DIR` (when outside the checkout), agent config directories, and Nunchiro's
//! `core.sock`. On non-macOS platforms or when `/usr/bin/sandbox-exec` is absent, callers receive
//! `Ok(false)` and never over-claim OS enforcement.
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

#[cfg(target_os = "macos")]
pub(super) const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
pub(super) const TERMINAL_DEVICES: &str = "(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/random\") (literal \"/dev/urandom\") (literal \"/dev/tty\") (literal \"/dev/ptmx\") (literal \"/dev/dtracehelper\") (regex #\"^/dev/ttys[0-9]+$\"))\n";
const GIT_DISCOVER_TIMEOUT: Duration = Duration::from_secs(5);

/// `settings.json` feature key gating live macOS Seatbelt wrapping of read-only seats (§1.4).
/// Defaults to `"off"` until cross-agent live probes complete; set to `"on"` to opt in.
pub const SEATBELT_FEATURE: &str = "orch.seatbelt";

/// Returns true only when `orch.seatbelt` is explicitly set to `"on"`.
pub fn seatbelt_enabled(features: &std::collections::BTreeMap<String, serde_json::Value>) -> bool {
    features.get(SEATBELT_FEATURE).and_then(|v| v.as_str()) == Some("on")
}

/// Configuration for the read-only checkout macOS Seatbelt wrapper (§1.4).
#[derive(Debug, Clone)]
pub struct ReadOnlyCheckout {
    /// Vault mounts require a default-deny write policy. Provider networking stays available.
    pub no_outbound: bool,
    /// Working tree directory to protect against all `file-write*` operations.
    pub checkout: PathBuf,
    /// Distinct `.git` directory and/or git common directory (e.g. for git worktrees).
    pub git_dirs: Vec<PathBuf>,
    /// Optional `CARGO_TARGET_DIR` allowed for writes when outside the denied checkout/git dirs.
    pub cargo_target_dir: Option<PathBuf>,
    /// Agent config directories allowed for writes (e.g. `~/.claude`, `~/.codex`, account dir).
    pub agent_config_dirs: Vec<PathBuf>,
    /// Nunchiro's `core.sock` path allowed for Unix socket connect/write.
    pub core_sock: Option<PathBuf>,
    /// MF-4: Nunchiro's home, denied as a whole: a read-only seat must not rewrite `settings.json` (to switch
    /// `orch.seatbelt` or `orch.close_guard` off) or `ledger.json` (to forge a core receipt).
    pub nunchiro_home: Option<PathBuf>,
    /// MF-4: what a seat still writes inside the home: the hook journal, its own ended marker and artifacts folder.
    pub home_writable: Vec<PathBuf>,
}

impl ReadOnlyCheckout {
    /// Builds a `ReadOnlyCheckout` for `checkout`, discovering real `.git` and git common dirs
    /// off-lock via `git rev-parse` plus standard writable temp/target/config/socket paths.
    pub fn discover(checkout: &Path, home: &Path, account_dir: Option<&Path>) -> Self {
        Self::from_git_dirs(checkout, home, account_dir, discover_git_dirs(checkout))
    }

    /// Like `discover`, but shares one `deadline` across all `git rev-parse` calls and fails
    /// closed with a timeout error when the budget expires rather than returning an incomplete
    /// list of protected `.git` directories.
    pub(crate) fn discover_within(
        checkout: &Path,
        home: &Path,
        account_dir: Option<&Path>,
        deadline: Instant,
    ) -> Result<Self, String> {
        let git_dirs = discover_git_dirs_within(checkout, deadline)?;
        Ok(Self::from_git_dirs(checkout, home, account_dir, git_dirs))
    }

    fn from_git_dirs(
        checkout: &Path,
        home: &Path,
        account_dir: Option<&Path>,
        mut git_dirs: Vec<PathBuf>,
    ) -> Self {
        git_dirs.sort();
        git_dirs.dedup();
        let mut agent_config_dirs = Vec::new();
        if let Some(user_home) = std::env::var_os("HOME").map(PathBuf::from) {
            for rel in [".claude", ".codex", ".config"] {
                agent_config_dirs.push(user_home.join(rel));
            }
        }
        if let Some(dir) = account_dir {
            agent_config_dirs.push(dir.to_path_buf());
        }
        Self {
            no_outbound: false,
            checkout: checkout.to_path_buf(),
            git_dirs,
            cargo_target_dir: std::env::var_os("CARGO_TARGET_DIR").map(PathBuf::from),
            agent_config_dirs,
            core_sock: Some(home.join("core.sock")),
            nunchiro_home: Some(home.to_path_buf()),
            home_writable: vec![home.join("hook-journal")],
        }
    }
}

/// Returns true only when macOS Seatbelt (`/usr/bin/sandbox-exec`) is available on this host.
pub fn seatbelt_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        Path::new(SANDBOX_EXEC).is_file()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn discover_git_dirs(checkout: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for flag in ["--show-toplevel", "--absolute-git-dir", "--git-common-dir"] {
        let Ok(out) =
            crate::process::git_read(checkout, &["rev-parse", flag], GIT_DISCOVER_TIMEOUT)
        else {
            continue;
        };
        push_git_dir(checkout, out, &mut dirs);
    }
    dirs
}

fn discover_git_dirs_within(checkout: &Path, deadline: Instant) -> Result<Vec<PathBuf>, String> {
    let mut dirs = Vec::new();
    for flag in ["--show-toplevel", "--absolute-git-dir", "--git-common-dir"] {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err("read-only checkout discovery timed out".into());
        }
        let out = match crate::process::git_read(
            checkout,
            &["rev-parse", flag],
            left.min(GIT_DISCOVER_TIMEOUT),
        ) {
            Ok(out) => out,
            Err(e)
                if e.contains("timed out")
                    || deadline.saturating_duration_since(Instant::now()).is_zero() =>
            {
                return Err(format!("read-only checkout discovery timed out: {e}"));
            }
            Err(_) => continue,
        };
        push_git_dir(checkout, out, &mut dirs);
    }
    Ok(dirs)
}

fn push_git_dir(checkout: &Path, out: Vec<u8>, dirs: &mut Vec<PathBuf>) {
    let Ok(text) = String::from_utf8(out) else {
        return;
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }
    let raw = PathBuf::from(trimmed);
    let abs = if raw.is_absolute() {
        raw
    } else {
        checkout.join(raw)
    };
    if let Ok(canon) = fs::canonicalize(&abs) {
        dirs.push(canon);
    } else {
        dirs.push(abs);
    }
}

fn discover_git_toplevel(checkout: &Path) -> Option<PathBuf> {
    let out = crate::process::git_read(
        checkout,
        &["rev-parse", "--show-toplevel"],
        GIT_DISCOVER_TIMEOUT,
    )
    .ok()?;
    let text = String::from_utf8(out).ok()?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let raw = PathBuf::from(trimmed);
    let abs = if raw.is_absolute() {
        raw
    } else {
        checkout.join(raw)
    };
    Some(canonical_or_parent(&abs))
}

pub(super) fn sbpl_literal(path: &Path) -> Result<String, String> {
    let text = path.to_str().ok_or("non-UTF-8 sandbox path")?;
    if text
        .chars()
        .any(|c| c.is_control() || c == '"' || c == '\\')
    {
        return Err("invalid sandbox path".into());
    }
    Ok(format!("\"{text}\""))
}

pub(super) fn canonical_or_parent(path: &Path) -> PathBuf {
    if let Ok(c) = fs::canonicalize(path) {
        return c;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(canon_parent) = fs::canonicalize(parent)
    {
        return canon_parent.join(name);
    }
    path.to_path_buf()
}

/// Rejects any candidate that either sits inside a denied path OR contains a denied path,
/// so an allowed parent folder can never reopen the checkout or its `.git` directory.
fn overlaps_denied(candidate: &Path, denied: &[PathBuf]) -> bool {
    denied
        .iter()
        .any(|d| candidate.starts_with(d) || d.starts_with(candidate))
}

fn collect_denied_paths(spec: &ReadOnlyCheckout) -> Result<Vec<PathBuf>, String> {
    let canon_checkout = fs::canonicalize(&spec.checkout).map_err(|e| {
        format!(
            "read-only sandbox checkout {}: {e}",
            spec.checkout.display()
        )
    })?;
    let mut set = BTreeSet::new();
    set.insert(canon_checkout.clone());
    if spec.checkout != canon_checkout {
        set.insert(spec.checkout.clone());
    }
    let git_dirs = if spec.git_dirs.is_empty() {
        discover_git_dirs(&canon_checkout)
    } else {
        spec.git_dirs.clone()
    };
    let mut has_toplevel = false;
    for dir in git_dirs {
        let canon = canonical_or_parent(&dir);
        if canon_checkout.starts_with(&canon) {
            has_toplevel = true;
        }
        set.insert(canon.clone());
        if dir != canon {
            set.insert(dir);
        }
    }
    if !has_toplevel && let Some(toplevel) = discover_git_toplevel(&canon_checkout) {
        set.insert(toplevel);
    }
    Ok(set.into_iter().collect())
}

/// Resolves a writable allow path for `ReadOnlyCheckout`: paths under `nunchiro_home` never follow a leaf or
/// intermediate symlink, and `<home>/antigravity-seats` itself can never be made writable (only a `profile-*` child).
fn resolve_readonly_writable(
    dir: &Path,
    homes: &BTreeSet<PathBuf>,
    ag_seats: &BTreeSet<PathBuf>,
) -> Result<(PathBuf, bool), String> {
    let in_home = homes.iter().any(|h| dir.starts_with(h));
    let resolved = if in_home {
        if fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()) {
            return Err(format!(
                "read-only sandbox writable path {} under nunchiro home must not be a symlink",
                dir.display()
            ));
        }
        for h in homes {
            if let Ok(rel) = dir.strip_prefix(h) {
                let mut cur = h.clone();
                for comp in rel.components() {
                    cur.push(comp);
                    if fs::symlink_metadata(&cur).is_ok_and(|m| m.file_type().is_symlink()) {
                        return Err(format!(
                            "read-only sandbox writable path {} under nunchiro home must not be a symlink",
                            dir.display()
                        ));
                    }
                }
            }
        }
        match (dir.parent(), dir.file_name()) {
            (Some(parent), Some(name)) => fs::canonicalize(parent)
                .unwrap_or_else(|_| parent.to_path_buf())
                .join(name),
            _ => dir.to_path_buf(),
        }
    } else {
        canonical_or_parent(dir)
    };
    if ag_seats.contains(&resolved) {
        return Err("read-only sandbox cannot allow writes to antigravity-seats parent".into());
    }
    let is_ag_seat = ag_seats.iter().any(|s| resolved.starts_with(s));
    if is_ag_seat {
        let valid = resolved.parent().is_some_and(|p| ag_seats.contains(p))
            && resolved
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("profile-"));
        if !valid {
            return Err(format!(
                "read-only sandbox antigravity seat path {} must be a direct profile-* folder",
                dir.display()
            ));
        }
    }
    Ok((resolved, is_ag_seat))
}

fn allow_core_socket(
    spec: &ReadOnlyCheckout,
    denied: &[PathBuf],
    sbpl: &mut String,
) -> Result<(), String> {
    if let Some(sock) = &spec.core_sock {
        let mut sock_paths = BTreeSet::new();
        sock_paths.insert(sock.clone());
        sock_paths.insert(canonical_or_parent(sock));
        for s in sock_paths {
            if !overlaps_denied(&s, denied) {
                let q = sbpl_literal(&s)?;
                sbpl.push_str(&format!("(allow file-write* (literal {q}))\n"));
                sbpl.push_str(&format!(
                    "(allow network-outbound (remote unix-socket (path-literal {q})))\n"
                ));
            }
        }
    }

    Ok(())
}

/// Builds a macOS Seatbelt (SBPL) profile that denies `file-write*` on the canonical checkout and
/// any distinct `.git` / common git directories while allowing `/tmp`, `CARGO_TARGET_DIR` (when
/// outside the denied paths), agent config directories, and `core.sock`.
///
/// In SBPL the last matching rule wins, so all checkout and `.git` denies are emitted last and
/// cannot be shadowed by `/tmp`, `CARGO_TARGET_DIR`, or symlinks pointing into the checkout.
pub fn readonly_checkout_policy(spec: &ReadOnlyCheckout) -> Result<String, String> {
    let denied = collect_denied_paths(spec)?;
    // MF-4: the home is denied before every allow, so its own writable spots (and an account folder kept in it) still
    // work; an allow that holds the whole home would reopen it and is left out.
    let homes: BTreeSet<PathBuf> = spec
        .nunchiro_home
        .iter()
        .flat_map(|h| [h.clone(), canonical_or_parent(h)])
        .collect();
    let holds_home = |p: &Path| homes.iter().any(|h| h.starts_with(p));
    let mut allow_subpaths: BTreeSet<PathBuf> = [
        PathBuf::from("/tmp"),
        PathBuf::from("/private/tmp"),
        PathBuf::from("/private/var/folders"),
    ]
    .into_iter()
    .collect();
    if spec.no_outbound {
        allow_subpaths.remove(Path::new("/private/var/folders"));
    }
    if let Some(tmpdir) = std::env::var_os("TMPDIR").map(PathBuf::from) {
        let canon = canonical_or_parent(&tmpdir);
        if !overlaps_denied(&canon, &denied) && !holds_home(&canon) {
            allow_subpaths.insert(canon);
        }
    }
    if !spec.no_outbound
        && let Some(target) = &spec.cargo_target_dir
    {
        let canon = canonical_or_parent(target);
        if !overlaps_denied(&canon, &denied) && !holds_home(&canon) {
            allow_subpaths.insert(canon);
        }
    }
    let ag_seats: BTreeSet<PathBuf> = homes
        .iter()
        .map(|h| h.join(super::daily::ANTIGRAVITY_SEATS_DIR))
        .collect();
    let mut markers = BTreeSet::new();
    let mut ag_seat_literals: BTreeSet<PathBuf> = BTreeSet::new();
    for dir in spec
        .agent_config_dirs
        .iter()
        .filter(|_| !spec.no_outbound)
        .chain(&spec.home_writable)
    {
        let (canon, is_ag_seat) = resolve_readonly_writable(dir, &homes, &ag_seats)?;
        if !overlaps_denied(&canon, &denied) && !holds_home(&canon) {
            if spec.no_outbound
                && canon.parent().is_some_and(|p| homes.contains(p))
                && canon
                    .file_name()
                    .is_some_and(|n| n.as_encoded_bytes().starts_with(b"agent-ended-"))
            {
                markers.insert(canon);
                continue;
            }
            if is_ag_seat {
                ag_seat_literals.insert(canon.clone());
            }
            allow_subpaths.insert(canon);
        }
    }

    allow_subpaths.retain(|p| !holds_home(p));
    let mut sbpl = String::from("(version 1)\n(allow default)\n");
    if spec.no_outbound {
        sbpl.push_str("(deny file-write*)\n");
        sbpl.push_str(TERMINAL_DEVICES);
    }
    for home in &homes {
        sbpl.push_str(&format!(
            "(deny file-write* (subpath {}))\n",
            sbpl_literal(home)?
        ));
    }
    let allows: Vec<String> = allow_subpaths
        .iter()
        .map(|p| sbpl_literal(p).map(|q| format!("(subpath {q})")))
        .collect::<Result<Vec<_>, _>>()?;
    sbpl.push_str(&format!("(allow file-write* {})\n", allows.join(" ")));

    for marker in markers {
        sbpl.push_str(&format!(
            "(allow file-write* (literal {}))\n",
            sbpl_literal(&marker)?
        ));
    }
    allow_core_socket(spec, &denied, &mut sbpl)?;
    protect_ancestors(&mut sbpl, &denied, &homes)?;
    for p in ag_seats.iter().chain(&ag_seat_literals) {
        let q = sbpl_literal(p)?;
        sbpl.push_str(&format!(
            "(deny file-write-unlink (literal {q}))\n(deny file-write-create (literal {q}))\n"
        ));
    }
    for dir in &denied {
        let q = sbpl_literal(dir)?;
        sbpl.push_str(&format!("(deny file-write* (subpath {q}))\n"));
    }
    Ok(sbpl)
}

fn protect_ancestors(
    sbpl: &mut String,
    denied: &[PathBuf],
    homes: &BTreeSet<PathBuf>,
) -> Result<(), String> {
    // A subpath deny does not cover the folders above it; renaming one (`mv /a/b /a/b.moved`) would carry the
    // checkout, its git folder or the home out from under the deny. No folder above them may be renamed or removed.
    let ancestors: BTreeSet<&Path> = denied
        .iter()
        .chain(homes)
        .flat_map(|p| p.ancestors().skip(1))
        .filter(|a| a.parent().is_some())
        .collect();
    for a in ancestors {
        sbpl.push_str(&format!(
            "(deny file-write-unlink (literal {}))\n",
            sbpl_literal(a)?
        ));
    }
    Ok(())
}

/// Wraps an argv vector in-place with `/usr/bin/sandbox-exec -p <policy> --` on macOS when
/// Seatbelt is available. Returns `Ok(true)` iff OS enforcement is active; `Ok(false)` when
/// Seatbelt is unavailable (never over-claiming enforcement).
pub fn wrap_readonly_argv(
    spec: &ReadOnlyCheckout,
    argv: &mut Vec<OsString>,
) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        if !seatbelt_available() {
            return Ok(false);
        }
        let policy = readonly_checkout_policy(spec)?;
        argv.splice(
            0..0,
            [
                OsString::from(SANDBOX_EXEC),
                OsString::from("-p"),
                OsString::from(policy),
                OsString::from("--"),
            ],
        );
        Ok(true)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (spec, argv);
        Ok(false)
    }
}

/// Builds a `std::process::Command` wrapped in macOS Seatbelt when available. Returns `(cmd, true)`
/// iff OS Seatbelt enforcement is active; `(cmd, false)` otherwise.
pub fn wrap_readonly_command(
    spec: &ReadOnlyCheckout,
    program: &str,
    args: &[String],
) -> Result<(Command, bool), String> {
    #[cfg(target_os = "macos")]
    {
        if seatbelt_available() {
            let policy = readonly_checkout_policy(spec)?;
            let mut cmd = crate::process::command(SANDBOX_EXEC);
            cmd.arg("-p").arg(policy).arg("--").arg(program).args(args);
            return Ok((cmd, true));
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = spec;
    let mut cmd = crate::process::command(program);
    cmd.args(args);
    Ok((cmd, false))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn scratch(name: &str) -> PathBuf {
        // Short `/tmp` path so `home/core.sock` stays under macOS `SUN_LEN` (104 bytes)
        // even when CI sets `TMPDIR` to a long `/var/folders/...` directory.
        let id = crate::store::new_id().unwrap();
        let dir = PathBuf::from("/tmp").join(format!("ns-ro-{name}-{}", &id[..8]));
        fs::create_dir_all(&dir).unwrap();
        fs::canonicalize(dir).unwrap()
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = crate::process::command("git")
            .current_dir(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    fn run_sh(spec: &ReadOnlyCheckout, cwd: &Path, script: &str) -> std::process::Output {
        let args = vec!["-c".to_string(), script.to_string()];
        let (mut cmd, enforced) = wrap_readonly_command(spec, "/bin/sh", &args).unwrap();
        assert!(enforced, "macOS Seatbelt must be active in probe test");
        cmd.current_dir(cwd).output().unwrap()
    }

    #[test]
    fn vault_regression_wall() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.scratch");
        let outside = tempfile::tempdir_in(dir).unwrap();
        let root = outside.path().canonicalize().unwrap();
        fs::create_dir(root.join(".claude")).unwrap();
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let home = temp.path().canonicalize().unwrap();
        let checkout = home.join("checkout");
        fs::create_dir(&checkout).unwrap();
        let _socket = UnixListener::bind(home.join("core.sock")).unwrap();
        let mut spec = ReadOnlyCheckout::discover(&checkout, &home, None);
        spec.no_outbound = true;
        let policy = readonly_checkout_policy(&spec).unwrap();
        assert!(
            policy.contains("(deny file-write*)")
                && policy.contains("(remote unix-socket")
                && !policy.contains("(deny network-outbound)")
        );
        for path in [".claude/settings.json", "outside"] {
            let out = run_sh(&spec, &root, &format!("echo bad > {path}"));
            assert!(
                !out.status.success() && !root.join(path).exists(),
                "{out:?}"
            );
        }
        let out = run_sh(
            &spec,
            &root,
            &format!(
                "/usr/bin/perl -MIO::Socket::UNIX -e 'IO::Socket::UNIX->new(Peer => \"{}/core.sock\") or die $!' ",
                home.display()
            ),
        );
        assert!(out.status.success(), "{out:?}");
    }
    fn assert_denied_writes(spec: &ReadOnlyCheckout, repo: &Path, wt: &Path, tmp_allowed: &Path) {
        // 1) Direct write into checkout MUST fail with OS permission denied.
        let out = run_sh(spec, wt, "echo bad > new.txt");
        assert!(!out.status.success(), "write to checkout must fail");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("Operation not permitted") || err.contains("Permission denied"),
            "expected OS permission error, got: {err}"
        );
        assert!(!wt.join("new.txt").exists());

        // 2) Modifying existing tracked file MUST fail and preserve content.
        let out = run_sh(spec, wt, "echo mut >> tracked.txt");
        assert!(!out.status.success());
        assert_eq!(
            fs::read_to_string(wt.join("tracked.txt")).unwrap(),
            "original\n"
        );

        // 3) Writing to worktree's real `.git/worktrees/feat` AND common `repo/.git/hooks` MUST fail!
        let common_hook = repo.join(".git/hooks/evil");
        let out = run_sh(spec, wt, &format!("echo x > '{}'", common_hook.display()));
        assert!(!out.status.success(), "write to common .git must fail");
        assert!(!common_hook.exists());

        let wt_git_dir = repo.join(".git/worktrees/wt/evil");
        let out = run_sh(spec, wt, &format!("echo x > '{}'", wt_git_dir.display()));
        assert!(!out.status.success(), "write to worktree gitdir must fail");
        assert!(!wt_git_dir.exists());

        // 4) Writing through symlinks inside /tmp pointing into checkout MUST fail!
        let file_link = tmp_allowed.join("escape-file");
        let dir_link = tmp_allowed.join("escape-dir");
        std::os::unix::fs::symlink(wt.join("tracked.txt"), &file_link).unwrap();
        std::os::unix::fs::symlink(wt, &dir_link).unwrap();

        let out = run_sh(spec, wt, &format!("echo bad > '{}'", file_link.display()));
        assert!(
            !out.status.success(),
            "write via file symlink into checkout must fail"
        );
        assert_eq!(
            fs::read_to_string(wt.join("tracked.txt")).unwrap(),
            "original\n"
        );

        let out = run_sh(
            spec,
            wt,
            &format!("echo bad > '{}/pwned.txt'", dir_link.display()),
        );
        assert!(
            !out.status.success(),
            "write via dir symlink into checkout must fail"
        );
        assert!(!wt.join("pwned.txt").exists());
    }

    #[test]
    fn seatbelt_readonly_denies_checkout_git_and_symlinks_allows_tmp_target_config_and_sock() {
        assert!(seatbelt_available());
        let root = scratch("probe");
        let repo = root.join("repo");
        let wt = root.join("wt");
        let tmp_allowed = root.join("tmp-ok");
        let cargo_target = root.join("cargo-target");
        let agent_cfg = root.join("agent-cfg");
        let home = root.join("nunchiro-home");
        for d in [&repo, &tmp_allowed, &cargo_target, &agent_cfg, &home] {
            fs::create_dir_all(d).unwrap();
        }
        git(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("tracked.txt"), "original\n").unwrap();
        git(&repo, &["add", "tracked.txt"]);
        git(&repo, &["commit", "-qm", "init"]);
        git(
            &repo,
            &["worktree", "add", "-q", "-b", "feat", wt.to_str().unwrap()],
        );

        let sock_path = home.join("core.sock");
        let _listener = UnixListener::bind(&sock_path).unwrap();

        let mut spec = ReadOnlyCheckout::discover(&wt, &home, Some(&agent_cfg));
        spec.cargo_target_dir = Some(cargo_target.clone());
        spec.core_sock = Some(sock_path.clone());

        assert_denied_writes(&spec, &repo, &wt, &tmp_allowed);

        // 5) Writing to /tmp, CARGO_TARGET_DIR, and agent config dir MUST succeed!
        let tmp_file = tmp_allowed.join("ok.txt");
        let target_file = cargo_target.join("artifact.bin");
        let cfg_file = agent_cfg.join("state.json");
        let out = run_sh(
            &spec,
            &wt,
            &format!(
                "echo ok > '{}' && echo ok > '{}' && echo ok > '{}'",
                tmp_file.display(),
                target_file.display(),
                cfg_file.display()
            ),
        );
        assert!(
            out.status.success(),
            "writes to /tmp, CARGO_TARGET_DIR, agent config must succeed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(tmp_file.exists() && target_file.exists() && cfg_file.exists());

        // 6) Connecting to Nunchiro's `core.sock` MUST succeed!
        let py = format!(
            "import socket; s=socket.socket(socket.AF_UNIX); s.connect('{}'); s.close()",
            sock_path.display()
        );
        let out = run_sh(&spec, &wt, &format!("python3 -c \"{}\"", py));
        assert!(
            out.status.success(),
            "connecting to core.sock must succeed: {}",
            String::from_utf8_lossy(&out.stderr)
        );

        // 7) Even if CARGO_TARGET_DIR points INSIDE the checkout, checkout write MUST stay denied!
        let mut hostile_spec = spec.clone();
        hostile_spec.cargo_target_dir = Some(wt.join("target"));
        let out = run_sh(
            &hostile_spec,
            &wt,
            "mkdir -p target && echo x > target/evil",
        );
        assert!(
            !out.status.success(),
            "CARGO_TARGET_DIR inside checkout must not punch a hole"
        );
        assert!(!wt.join("target/evil").exists());

        let _ = fs::remove_dir_all(root);
    }

    /// MF-4: a sandboxed read-only seat cannot rewrite Nunchiro's `settings.json` / `ledger.json` or move the checkout
    /// away by renaming a folder above it, while `core.sock`, the hook journal and its ended marker still work.
    #[test]
    fn mf4_seatbelt_protects_nunchiro_home_and_checkout_ancestors() {
        assert!(seatbelt_available());
        let root = scratch("mf4-home");
        let parent = root.join("parent");
        let repo = parent.join("repo");
        let home = root.join("nunchiro-home");
        for d in [&repo, &home] {
            fs::create_dir_all(d).unwrap();
        }
        git(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("tracked.txt"), "original\n").unwrap();
        git(&repo, &["add", "tracked.txt"]);
        git(&repo, &["commit", "-qm", "init"]);
        fs::write(home.join("settings.json"), "{}\n").unwrap();
        fs::write(home.join("ledger.json"), "{}\n").unwrap();
        let sock_path = home.join("core.sock");
        let _listener = UnixListener::bind(&sock_path).unwrap();
        let mut spec = ReadOnlyCheckout::discover(&repo, &home, None);
        let marker = home.join("agent-ended-s1");
        spec.home_writable.push(marker.clone());

        for script in [
            format!(
                "echo '{{\"orch.seatbelt\":\"off\"}}' > '{}'",
                home.join("settings.json").display()
            ),
            format!("echo forged > '{}'", home.join("ledger.json").display()),
            format!(
                "mv '{}' '{}'",
                parent.display(),
                root.join("moved").display()
            ),
            format!(
                "mv '{}' '{}'",
                home.display(),
                root.join("home-moved").display()
            ),
        ] {
            let out = run_sh(&spec, &root, &script);
            assert!(!out.status.success(), "MF-4: `{script}` must be denied");
        }
        assert_eq!(
            fs::read_to_string(home.join("settings.json")).unwrap(),
            "{}\n"
        );
        assert_eq!(
            fs::read_to_string(home.join("ledger.json")).unwrap(),
            "{}\n"
        );
        assert!(
            repo.join("tracked.txt").exists(),
            "the checkout's parent was renamed"
        );

        let journal = home.join("hook-journal");
        let out = run_sh(
            &spec,
            &root,
            &format!(
                "mkdir -p '{}' && echo j > '{}/e.json' && echo 0 > '{}'",
                journal.display(),
                journal.display(),
                marker.display()
            ),
        );
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let py = format!(
            "import socket; s=socket.socket(socket.AF_UNIX); s.connect('{}'); s.close()",
            sock_path.display()
        );
        let out = run_sh(&spec, &root, &format!("python3 -c \"{py}\""));
        assert!(
            out.status.success(),
            "core.sock: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn seatbelt_readonly_subdir_denies_repo_root_escape_and_rejects_containing_allow_dirs() {
        assert!(seatbelt_available());
        let root = scratch("subdir-escape");
        let repo = root.join("repo");
        let subdir = repo.join("crates/foo");
        let tmp_allowed = root.join("tmp-ok");
        let cargo_target = root.join("cargo-target");
        let home = root.join("nunchiro-home");
        for d in [&subdir, &tmp_allowed, &cargo_target, &home] {
            fs::create_dir_all(d).unwrap();
        }
        git(&repo, &["init", "-q", "-b", "main"]);
        fs::write(repo.join("root.txt"), "root\n").unwrap();
        git(&repo, &["add", "root.txt"]);
        git(&repo, &["commit", "-qm", "init"]);

        // Construct a spec starting in `repo/crates/foo` with a parent directory (`root`) that
        // CONTAINS `repo` passed as an agent config dir and another spec with `root` as cargo target.
        let mut spec = ReadOnlyCheckout::discover(&subdir, &home, Some(&root));
        spec.cargo_target_dir = Some(cargo_target.clone());

        // Containing parent `root` MUST NOT be emitted into allow_subpaths!
        let policy = readonly_checkout_policy(&spec).unwrap();
        assert!(
            !policy.contains(&format!("(subpath \"{}\")", root.display())),
            "containing parent folder must never be added to allow_subpaths: {policy}"
        );
        let mut parent_target_spec = spec.clone();
        parent_target_spec.cargo_target_dir = Some(root.clone());
        let policy2 = readonly_checkout_policy(&parent_target_spec).unwrap();
        assert!(
            !policy2.contains(&format!("(subpath \"{}\")", root.display())),
            "containing CARGO_TARGET_DIR must never be added to allow_subpaths: {policy2}"
        );

        // Escaping via `../` from `repo/crates/foo` into `repo/escape.txt` MUST fail!
        let out = run_sh(&spec, &subdir, "echo bad > ../../escape.txt");
        assert!(
            !out.status.success(),
            "subdirectory read-only seat must not escape via ../ to write in repo root"
        );
        assert!(!repo.join("escape.txt").exists());

        // Writing to /tmp and external CARGO_TARGET_DIR MUST still succeed!
        let tmp_file = tmp_allowed.join("ok.txt");
        let target_file = cargo_target.join("ok.bin");
        let out = run_sh(
            &spec,
            &subdir,
            &format!(
                "echo ok > '{}' && echo ok > '{}'",
                tmp_file.display(),
                target_file.display()
            ),
        );
        assert!(
            out.status.success(),
            "writes to /tmp and external CARGO_TARGET_DIR must succeed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(tmp_file.exists() && target_file.exists());

        let _ = fs::remove_dir_all(root);
    }
}
