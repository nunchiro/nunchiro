//! Read-only, bounded `Request::FolderProbe { repos, hints }` discovery on the destination core.
//! Walks the filesystem strictly in Rust (no shell text, no subprocesses, no clones, no writes).
//! Search order: relative hints first, then `~/Projects`, `~/Developer`, `~/src`, `~/code`,
//! `~/work`, `~/repos` up to depth 3; bounded to 5 s and 2,000 directories.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Component, Path, PathBuf},
    time::{Duration, Instant},
};

pub const MAX_DIRS: usize = 2_000;
pub const MAX_DURATION: Duration = Duration::from_secs(5);
pub const MAX_DEPTH: usize = 3;
const MAX_REPOS: usize = 128;
const MAX_HINTS: usize = 128;
const GIT_CONFIG_MAX: u64 = 64 * 1024;

const DEFAULT_ROOTS: &[&str] = &["Projects", "Developer", "src", "code", "work", "repos"];
const SKIP_DIRS: &[&str] = &["node_modules", "target", ".git", "Library", ".Trash"];

#[derive(Debug, Clone, Copy)]
pub struct ProbeLimits {
    pub max_dirs: usize,
    pub max_duration: Duration,
    pub max_depth: usize,
}

impl Default for ProbeLimits {
    fn default() -> Self {
        Self {
            max_dirs: MAX_DIRS,
            max_duration: MAX_DURATION,
            max_depth: MAX_DEPTH,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
pub struct ProbeResult {
    pub matches: BTreeMap<String, Vec<PathBuf>>,
    pub dirs_scanned: usize,
    pub truncated: bool,
}

/// Normalise a git remote `origin` URL: strip scheme, user, default port, trailing `.git` and `/`,
/// and lowercase the host (preserving path case).
pub fn normalize_origin(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(char::is_control) {
        return None;
    }
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
        .or_else(|| trimmed.strip_prefix("git://"))
        .unwrap_or(trimmed);
    let has_scheme = without_scheme.len() != trimmed.len();
    // Strip optional userinfo (`git@`, `user:pass@`) before the first `/` or `:`.
    let after_user = match without_scheme.find('@') {
        Some(at) if without_scheme[..at].find('/').is_none() => &without_scheme[at + 1..],
        _ => without_scheme,
    };
    let (host_part, path_part) = if has_scheme {
        let (h, p) = after_user.split_once('/')?;
        (strip_default_port(h), p)
    } else if let Some((h, p)) = after_user.split_once(':') {
        // SCP syntax `github.com:org/repo.git` or already-normalized `github.com/org/repo`.
        if h.contains('/') {
            let (h2, p2) = after_user.split_once('/')?;
            (strip_default_port(h2), p2)
        } else {
            (h, p)
        }
    } else {
        let (h, p) = after_user.split_once('/')?;
        (strip_default_port(h), p)
    };
    let host = host_part.trim().to_ascii_lowercase();
    let mut path = path_part.trim().trim_matches('/');
    if let Some(stripped) = path.strip_suffix(".git") {
        path = stripped.trim_end_matches('/');
    }
    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some(format!("{host}/{path}"))
}

fn strip_default_port(host: &str) -> &str {
    if let Some((h, port)) = host.rsplit_once(':')
        && matches!(port, "22" | "80" | "443")
    {
        return h;
    }
    host
}

/// Read `<dir>/.git/config` directly in pure Rust (no shell, no subprocess) and return
/// the normalised `remote "origin"` URL if present.
pub fn read_git_origin(dir: &Path) -> Option<String> {
    let git_dir = dir.join(".git");
    let meta = fs::symlink_metadata(&git_dir).ok()?;
    if !meta.file_type().is_dir() {
        return None;
    }
    let config_path = git_dir.join("config");
    let cmeta = fs::symlink_metadata(&config_path).ok()?;
    if !cmeta.file_type().is_file() {
        return None;
    }
    let file = fs::File::open(&config_path).ok()?;
    let mut buf = String::new();
    file.take(GIT_CONFIG_MAX).read_to_string(&mut buf).ok()?;
    parse_origin_from_git_config(&buf)
}

fn parse_origin_from_git_config(text: &str) -> Option<String> {
    let mut in_origin = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let header = trimmed[1..trimmed.len() - 1].trim();
            in_origin = header.eq_ignore_ascii_case("remote \"origin\"");
            continue;
        }
        if in_origin
            && let Some((k, v)) = trimmed.split_once('=')
            && k.trim().eq_ignore_ascii_case("url")
        {
            return normalize_origin(v.trim());
        }
    }
    None
}

/// Sanitize a relative hint path so it can never escape `home_dir`.
fn safe_relative_hint(home_dir: &Path, hint: &str) -> Option<PathBuf> {
    if hint.is_empty() || hint.len() > 512 || hint.chars().any(char::is_control) {
        return None;
    }
    let rel = Path::new(hint);
    if rel.is_absolute() {
        return None;
    }
    let mut out = home_dir.to_path_buf();
    for comp in rel.components() {
        match comp {
            Component::Normal(part) => out.push(part),
            _ => return None,
        }
    }
    Some(out)
}

/// Run a strictly read-only, bounded discovery under `home_dir`.
pub fn probe(
    home_dir: &Path,
    repos: &[String],
    hints: &[String],
    limits: ProbeLimits,
) -> ProbeResult {
    let want: BTreeSet<String> = repos
        .iter()
        .take(MAX_REPOS)
        .filter_map(|r| normalize_origin(r))
        .collect();
    let mut matches: BTreeMap<String, BTreeSet<PathBuf>> = BTreeMap::new();
    if want.is_empty() {
        return ProbeResult {
            matches: BTreeMap::new(),
            dirs_scanned: 0,
            truncated: false,
        };
    }

    let started = Instant::now();
    let mut visited: BTreeSet<PathBuf> = BTreeSet::new();
    let mut dirs_scanned = 0usize;
    let mut truncated = false;

    let mut check_dir = |dir: &Path, scanned: &mut usize, trunc: &mut bool| -> bool {
        if *scanned >= limits.max_dirs || started.elapsed() >= limits.max_duration {
            *trunc = true;
            return false;
        }
        let Ok(meta) = fs::symlink_metadata(dir) else {
            return false;
        };
        if !meta.file_type().is_dir() {
            return false;
        }
        let canon = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if !visited.insert(canon.clone()) {
            return false;
        }
        *scanned += 1;
        if let Some(origin) = read_git_origin(&canon) {
            if want.contains(&origin) {
                matches.entry(origin).or_default().insert(canon);
            }
            // Do not descend inside a git repository once matched/inspected.
            return false;
        }
        true
    };

    // 1. Check relative hints first.
    for hint in hints.iter().take(MAX_HINTS) {
        if let Some(candidate) = safe_relative_hint(home_dir, hint) {
            let _ = check_dir(&candidate, &mut dirs_scanned, &mut truncated);
            if truncated {
                break;
            }
        }
    }

    // 2. Walk standard search roots in spec order up to `limits.max_depth`.
    if !truncated {
        let mut queue: std::collections::VecDeque<(PathBuf, usize)> = DEFAULT_ROOTS
            .iter()
            .map(|root| (home_dir.join(root), 0))
            .collect();
        while let Some((dir, depth)) = queue.pop_front() {
            if truncated {
                break;
            }
            let descend = check_dir(&dir, &mut dirs_scanned, &mut truncated);
            if !descend || depth >= limits.max_depth || truncated {
                continue;
            }
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            let mut children: Vec<PathBuf> = entries
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name();
                    let name_str = name.to_string_lossy();
                    if name_str.starts_with('.') || SKIP_DIRS.contains(&name_str.as_ref()) {
                        return None;
                    }
                    let path = e.path();
                    fs::symlink_metadata(&path)
                        .ok()
                        .is_some_and(|m| m.file_type().is_dir())
                        .then_some(path)
                })
                .collect();
            children.sort();
            for child in children {
                queue.push_back((child, depth + 1));
            }
        }
    }

    ProbeResult {
        matches: matches
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().collect()))
            .collect(),
        dirs_scanned,
        truncated,
    }
}

/// Default destination home directory for `Request::FolderProbe` (respects `HOME`).
pub fn destination_home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store;

    fn mk_repo(path: &Path, url: &str) {
        fs::create_dir_all(path.join(".git")).unwrap();
        fs::write(
            path.join(".git/config"),
            format!("[remote \"origin\"]\n\turl = {url}\n"),
        )
        .unwrap();
    }

    #[test]
    fn normalize_origin_handles_https_ssh_scp_case_and_git_suffix() {
        for raw in [
            "https://github.com/Acme/App.git",
            "https://user@GitHub.COM:443/Acme/App.git/",
            "ssh://git@github.com:22/Acme/App.git",
            "git@GitHub.com:Acme/App.git",
            "git://github.com/Acme/App",
            "github.com/Acme/App",
        ] {
            assert_eq!(
                normalize_origin(raw).as_deref(),
                Some("github.com/Acme/App"),
                "raw={raw}"
            );
        }
        assert_eq!(normalize_origin(""), None);
        assert_eq!(normalize_origin("https://github.com/"), None);
    }

    #[test]
    fn probe_discovers_by_hint_and_roots_without_writing_and_respects_dir_bound() {
        let dir = std::env::temp_dir().join(format!("ns-fprobe-{}", store::new_id().unwrap()));
        fs::create_dir_all(&dir).unwrap();
        let repo_a = dir.join("Projects/alpha");
        let repo_b = dir.join("work/nested/beta");
        mk_repo(&repo_a, "git@GitHub.com:org/alpha.git");
        mk_repo(&repo_b, "https://github.com/org/beta.git");

        let res = probe(
            &dir,
            &[
                "https://github.com/org/alpha.git".into(),
                "github.com/org/beta".into(),
            ],
            &["Projects/alpha".into(), "../escape".into()],
            ProbeLimits::default(),
        );
        assert!(!res.truncated);
        assert_eq!(
            res.matches.get("github.com/org/alpha").unwrap(),
            &vec![fs::canonicalize(&repo_a).unwrap()]
        );
        assert_eq!(
            res.matches.get("github.com/org/beta").unwrap(),
            &vec![fs::canonicalize(&repo_b).unwrap()]
        );

        // Enforce tight directory bound: scanning stops cleanly with truncated=true.
        for i in 0..25 {
            fs::create_dir_all(dir.join(format!("src/d{i:02}"))).unwrap();
        }
        let bounded = probe(
            &dir,
            &["github.com/org/never".into()],
            &[],
            ProbeLimits {
                max_dirs: 5,
                max_duration: Duration::from_secs(5),
                max_depth: 3,
            },
        );
        assert!(bounded.truncated);
        assert_eq!(bounded.dirs_scanned, 5);

        // Enforce tight time bound: zero duration truncates immediately without scanning.
        let timed = probe(
            &dir,
            &["github.com/org/never".into()],
            &[],
            ProbeLimits {
                max_dirs: 2000,
                max_duration: Duration::ZERO,
                max_depth: 3,
            },
        );
        assert!(timed.truncated);
        assert_eq!(timed.dirs_scanned, 0);

        let _ = fs::remove_dir_all(&dir);
    }
}
