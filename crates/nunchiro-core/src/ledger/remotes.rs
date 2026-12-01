//! What a project's git remotes mean for the no-card route into its default branch (`ops::route_here`): a remote on
//! a host is a pull-request host, a remote that is a folder on this Mac is none. Read as git would use them; whatever
//! does not read, or is not surely a folder, counts as a host.
use std::path::Path;

/// The project's remotes, for the route into its default branch.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Remotes {
    None,
    /// Every URL of every remote is a folder on this Mac (`local_url`): no pull-request host.
    Local,
    /// A remote on a host: the default branch changes only through a pull request.
    Hosted,
}

/// The remotes as git would use them: each remote's fetch and push URLs, after `insteadOf` rewrites. Whatever does not
/// read counts as a host: the pull-request route, never a local merge past a host's checks.
// shortcut: any hosted remote counts as "main changes only through pull requests"; read the host's branch rules (gh)
// to tell a direct-push repository apart when one asks for it.
pub(crate) fn remotes(project: &Path) -> Remotes {
    let read = |args: &[&str]| {
        crate::process::git_read(project, args, std::time::Duration::from_secs(10))
            .map(|o| String::from_utf8_lossy(&o).into_owned())
    };
    let (Ok(names), Ok(config)) = (read(&["remote"]), read(&["config", "--list", "-z"])) else {
        return Remotes::Hosted;
    };
    let names: Vec<&str> = names.lines().filter(|n| !n.trim().is_empty()).collect();
    // What the remotes' own URLs do not show: a remote with a foreign helper (`vcs`), and a branch or push default
    // that names a URL or a path instead of a remote (git takes such a value as a remote of its own). A plain name
    // that is no remote here reaches nothing.
    for (key, value) in config.split('\0').filter_map(|e| e.split_once('\n')) {
        let helper = key.starts_with("remote.") && key.ends_with(".vcs");
        let names_remote = key == "remote.pushdefault"
            || key.starts_with("branch.")
                && (key.ends_with(".remote") || key.ends_with(".pushremote"));
        if helper
            || names_remote && value != "." && !names.contains(&value) && value.contains([':', '/'])
        {
            return Remotes::Hosted;
        }
    }
    let mut found = Remotes::None;
    for name in names {
        for push in [&[][..], &["--push"][..]] {
            let args = [&["remote", "get-url", "--all"][..], push, &[name][..]].concat();
            match read(&args) {
                Ok(urls) if !urls.trim().is_empty() && urls.lines().all(local_url) => {
                    found = Remotes::Local
                }
                _ => return Remotes::Hosted,
            }
        }
    }
    found
}

/// Whether git reads `url` as a folder on this Mac: a `file://` URL, or a path, which has no `:` before its first `/`
/// (how git tells a path from `host:path`). A scheme, `host:path`, a helper (`x::y`) or nothing is not one.
pub(crate) fn local_url(url: &str) -> bool {
    if url.starts_with("file://") {
        return true;
    }
    match (url.find(':'), url.find('/')) {
        (None, _) => !url.is_empty(),
        (Some(colon), Some(slash)) => slash < colon,
        (Some(_), None) => false,
    }
}
