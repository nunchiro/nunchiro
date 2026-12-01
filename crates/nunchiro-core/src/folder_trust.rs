//! Whether an agent already trusts a folder, read from the agent's own config. The core picks its Reviewer's family
//! by it (`ledger::reviewer_kind`), so no seat the core staffs starts into an agent's question about a folder: only
//! the owner's own click answers that one, and nothing is trusted ahead of time. Only reads; never writes any agent's
//! config.
use crate::accounts::Agent;
use crate::api::AgentKind;
use std::path::{Path, PathBuf};

/// A session of `agent` on the config folder `config_dir` (an account's; `None`: "Your own") would start in `folder`
/// with no question about it. Codex: its one rule (`codex_sandbox::trusted`). Claude: `claude_accepted`. A config
/// that is missing, unreadable or malformed answers false: the pick then stays in the writer's family.
pub(crate) fn trusts(agent: Agent, folder: &Path, config_dir: Option<&Path>) -> bool {
    // Both agents key a folder by the real path they run in.
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    match agent {
        Agent::Codex => crate::accounts::config_home(AgentKind::Codex, config_dir)
            .filter(|home| home.is_absolute())
            .is_some_and(|home| crate::codex_sandbox::trusted(&folder, &home)),
        Agent::Claude => {
            claude_file(config_dir).is_some_and(|file| claude_accepted(&folder, &file))
        }
    }
}

/// Claude's own config file: `.claude.json` in its config folder (an account's, else the core's own variable), else in
/// the user's home.
fn claude_file(config_dir: Option<&Path>) -> Option<PathBuf> {
    let dir = config_dir
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os(crate::accounts::variable(Agent::Claude)).map(PathBuf::from));
    let dir = match dir {
        Some(dir) => dir,
        None => PathBuf::from(std::env::var_os("HOME")?),
    };
    Some(dir.join(".claude.json")).filter(|file| file.is_absolute())
}

/// Claude marks a folder the owner accepted as `projects.<folder>.hasTrustDialogAccepted = true` in `file`. It asks
/// nothing in that folder, in a folder under it, and in a linked worktree of that repository.
// shortcut: read from Claude's config shape and one trial's notes (a worktree of an accepted repository asked nothing),
// not measured against each Claude version; where Claude asks after all, the seat waits on the owner's card as before.
fn claude_accepted(folder: &Path, file: &Path) -> bool {
    let Some(config) = crate::extensions::agent_json(file) else {
        return false;
    };
    let (_, main) = crate::codex_sandbox::git_roots(folder);
    folder.ancestors().chain(main.as_deref()).any(|path| {
        config
            .get("projects")
            .and_then(|all| all.get(path.to_string_lossy().as_ref()))
            .and_then(|project| project.get("hasTrustDialogAccepted"))
            == Some(&serde_json::Value::Bool(true))
    })
}

const NOT_TRUSTED: &str = " has not been trusted in this folder yet";

/// The pick's reason when `agent` (its name) is signed in but has not been trusted in the seat's folder.
pub(crate) fn reason(agent: &str) -> String {
    format!("Same family: {agent}{NOT_TRUSTED}")
}

/// The room line for a pick with that reason (`None` for any other): the review runs on `same`, why, that nothing
/// waits, and how the owner trusts the other agent here. It names no task, so a place hears it once (`said`).
pub(crate) fn line(same: AgentKind, why: &str) -> Option<String> {
    let agent = why
        .split_once(NOT_TRUSTED)?
        .0
        .strip_prefix("Same family: ")?;
    Some(format!(
        "The Reviewer runs on {same:?}, the writer's own family: {agent}{NOT_TRUSTED}. The task goes on and nothing \
         waits. For a Reviewer on {agent} here, the owner opens a session of {agent} in this project once and answers \
         its question about the folder; only the owner's own click trusts a folder."
    ))
}

/// `line` is such a line and the room of `place` already holds it from the core (a team line; an agent's message with
/// the same words is not it): said once per place, not per task. A room that cannot be read says it again.
pub(crate) fn said(home: &Path, place: &Path, line: &str) -> bool {
    use crate::room::{By, Kind};
    line.contains(NOT_TRUSTED)
        && crate::room::Log::open(home, place)
            .find(|m| m.kind == Kind::Team && m.created_by == By::Core && m.body == line)
            .is_ok_and(|found| !found.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn scratch(tag: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.scratch")
            .join(format!("folder-trust-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root.canonicalize().unwrap()
    }
    fn accepted(folder: &Path) -> String {
        serde_json::json!({"projects": {folder.to_string_lossy(): {"hasTrustDialogAccepted": true}}})
            .to_string()
    }

    /// A linked worktree of a repository the agent trusts is trusted for both agents, by the main repository's
    /// entry; an entry for another folder, or none, is not. The config files are byte-identical after.
    #[test]
    fn a_worktree_of_a_trusted_repository_is_trusted() {
        let root = scratch("worktree");
        let (repo, wt, config) = (root.join("repo"), root.join("wt"), root.join("config"));
        let gitdir = repo.join(".git/worktrees/wt");
        fs::create_dir_all(&gitdir).unwrap();
        fs::create_dir_all(wt.join("sub")).unwrap();
        fs::create_dir_all(&config).unwrap();
        fs::write(wt.join(".git"), format!("gitdir: {}\n", gitdir.display())).unwrap();
        let both = |folder: &Path| {
            [Agent::Claude, Agent::Codex].map(|agent| trusts(agent, folder, Some(&config)))
        };
        assert_eq!(both(&wt), [false, false], "no config");
        let write = |folder: &Path| {
            let codex = format!(
                "[projects.\"{}\"]\ntrust_level = \"trusted\"\n",
                folder.display()
            );
            fs::write(config.join("config.toml"), &codex).unwrap();
            fs::write(config.join(".claude.json"), accepted(folder)).unwrap();
            (codex, accepted(folder))
        };
        let (codex, claude) = write(&repo);
        assert_eq!(both(&wt), [true, true], "the main repository");
        assert_eq!(both(&repo), [true, true]);
        // Under the worktree: Claude by the folder above; Codex by the git root.
        assert_eq!(both(&wt.join("sub")), [true, true]);
        // A `.git` that names the same entry by a relative path (git's relative-paths setting) is the same worktree;
        // one that names an entry the repository does not hold is no worktree of it, however it is written.
        let none = repo.join(".git/worktrees/none");
        for (name, gitdir, trusted) in [
            ("rel", "../repo/.git/worktrees/wt".to_string(), true),
            (
                "forged-rel",
                "../repo/.git/worktrees/none".to_string(),
                false,
            ),
            ("forged", none.display().to_string(), false),
        ] {
            let wt = root.join(name);
            fs::create_dir_all(&wt).unwrap();
            fs::write(wt.join(".git"), format!("gitdir: {gitdir}\n")).unwrap();
            assert_eq!(both(&wt), [trusted, trusted], "{name}");
        }
        assert_eq!(
            fs::read_to_string(config.join("config.toml")).unwrap(),
            codex
        );
        assert_eq!(
            fs::read_to_string(config.join(".claude.json")).unwrap(),
            claude
        );
        write(&root.join("other"));
        assert_eq!(both(&wt), [false, false], "another folder");
        // A config that is no regular file: not trusted, and no wait.
        for name in ["config.toml", ".claude.json"] {
            fs::remove_file(config.join(name)).unwrap();
            std::os::unix::fs::symlink("/dev/zero", config.join(name)).unwrap();
        }
        assert_eq!(both(&wt), [false, false], "/dev/zero");
        fs::remove_dir_all(root).unwrap();
    }

    /// The line is for the trust reason alone, and a place's room holds it once.
    #[test]
    fn the_room_hears_the_trust_line_once_per_place() {
        let home = scratch("line");
        let why = reason("Codex") + " (the latest of 2 writers, Builder · b)";
        let said_line = line(AgentKind::Claude, &why).unwrap();
        assert!(said_line.starts_with("The Reviewer runs on Claude"));
        assert_eq!(
            line(AgentKind::Claude, "Same family: Codex is not signed in"),
            None
        );
        let (place, other) = (home.join("a"), home.join("b"));
        assert!(!said(&home, &place, &said_line));
        // An agent's own message with the same words is not the core's line.
        crate::room::Log::open(&home, &place)
            .typed(
                "builder",
                "lead",
                said_line.clone(),
                crate::room::By::Agent,
                None,
            )
            .unwrap();
        assert!(!said(&home, &place, &said_line), "an agent's message");
        let note = crate::advance::team_note(&said_line, None);
        crate::room::Log::open(&home, &place)
            .team("lead", said_line.clone(), note)
            .unwrap();
        assert!(said(&home, &place, &said_line), "once per place");
        assert!(
            !said(&home, &other, &said_line),
            "another place has not heard it"
        );
        assert!(!said(&home, &place, "The Reviewer on Codex did not start"));
        fs::remove_dir_all(home).unwrap();
    }
}
