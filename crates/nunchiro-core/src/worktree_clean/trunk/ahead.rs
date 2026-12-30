//! How many commits of a folder are neither in the default branch as last fetched nor in the project's own checkout: a
//! pushed branch that is not merged has some, though nothing of it is unpushed. One git run counts a whole project, and
//! its answer is kept: a list every 30 s runs none.
use super::{read_by, trunk};
use crate::api::Worktree;
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant, SystemTime},
};

/// The counts of all the projects of a list share this time; a folder without a count has no `ahead`.
const LIMIT: Duration = Duration::from_secs(3);
/// A count older than this is made again. What the facts of a folder do not show (a fetch, a commit in the project's
/// own checkout, a commit that was pushed before the next list) may be this old.
const OLD: Duration = Duration::from_secs(5 * 60);

/// What the list's other facts say of a folder: its branch, `unpushed`, `upstream`, and whether it is proved merged.
type Sign = (Option<String>, u32, bool, bool);
#[derive(Default)]
struct Kept {
    at: Option<Instant>,
    signs: BTreeMap<PathBuf, Sign>,
    ahead: BTreeMap<PathBuf, u32>,
}
/// By project. A count holds its project's lock, so lists that overlap wait for one count.
static KEPT: LazyLock<Mutex<BTreeMap<PathBuf, Arc<Mutex<Kept>>>>> = LazyLock::new(Default::default);

/// Fills in `facts.ahead` and `facts.made_at`. `detached`: the folders on no branch. `busy`: where a session runs; the
/// tree shows it instead of the count, so its commits make no new one.
pub(super) fn count(worktrees: &mut [Worktree], detached: &[PathBuf], busy: &[PathBuf]) {
    let mut projects: BTreeMap<PathBuf, Vec<&mut Worktree>> = BTreeMap::new();
    for w in worktrees.iter_mut().filter(|w| w.facts.is_some()) {
        projects.entry(w.project.clone()).or_default().push(w);
    }
    let until = Instant::now() + LIMIT;
    for (project, folders) in projects {
        let signs = folders.iter().filter_map(|w| {
            let f = w.facts.as_ref()?;
            let branch = (!detached.contains(&w.path)).then(|| w.branch.clone());
            let sign = (branch, f.unpushed, f.upstream, f.merged.is_some());
            Some((w.path.clone(), sign))
        });
        let signs: BTreeMap<_, _> = signs.collect();
        let mut all = KEPT.lock().unwrap_or_else(|e| e.into_inner());
        let kept = all.entry(project.clone()).or_default().clone();
        drop(all);
        let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
        if !kept.serves(&signs, busy, Instant::now()) {
            // Out of time, it is kept as none only when no other project used the time: else the next list asks again.
            let whole = until.saturating_duration_since(Instant::now()) > LIMIT * 9 / 10;
            let ahead = counts(&project, &signs, until).unwrap_or_default();
            let at = Some(Instant::now()).filter(|now| whole || *now < until);
            *kept = Kept { at, signs, ahead };
        }
        for w in folders {
            let Some(facts) = &mut w.facts else { continue };
            // The proof may have found commits that only the folder's log has.
            let lost = facts.ahead.unwrap_or(0);
            facts.ahead = kept.ahead.get(&w.path).map(|n| lost.max(*n));
            facts.made_at = made_at(&w.path);
        }
    }
}

impl Kept {
    fn serves(&self, signs: &BTreeMap<PathBuf, Sign>, busy: &[PathBuf], now: Instant) -> bool {
        let fresh = self.at.is_some_and(|at| now.duration_since(at) < OLD);
        let idle = |path: &&PathBuf| !busy.iter().any(|b| b.starts_with(path));
        let mut paths = signs.keys().filter(idle);
        fresh && paths.all(|path| self.signs.get(path) == signs.get(path))
    }
}

/// Git writes a folder's `.git` file when it makes the folder. Not every file system keeps that time.
fn made_at(path: &Path) -> Option<u64> {
    let made = std::fs::symlink_metadata(path.join(".git")).ok()?;
    let made = made.created().ok()?.duration_since(SystemTime::UNIX_EPOCH);
    Some(made.ok()?.as_millis() as u64)
}

/// Every folder's count, or none when git cannot say or takes too long.
fn counts(
    project: &Path,
    signs: &BTreeMap<PathBuf, Sign>,
    until: Instant,
) -> Option<BTreeMap<PathBuf, u32>> {
    let head = read_by(project, &["rev-parse", "--verify", "HEAD"], Some(until))?;
    let mut bases = vec![head.trim().to_string()];
    bases.extend(trunk(project, Some(until)).into_iter().flat_map(|t| t.2));
    let atom = |b: &String| format!(" %(ahead-behind:{b})");
    let atoms: String = bases.iter().map(atom).collect();
    // As in `reached`: only a branch that a folder is on has a line of words.
    let format = [
        "--format=%(if)%(worktreepath)%(then)%(refname)",
        &atoms,
        "%(end)",
    ]
    .concat();
    let ask = ["for-each-ref", &format, "refs/heads/"];
    let out = read_by(project, &ask, Some(until))?;
    let by_ref = out.lines().filter_map(|line| {
        let mut words = line.split(' ');
        let name = words.next()?.strip_prefix("refs/heads/")?;
        // Each base gives two numbers, ahead and behind. The smaller `ahead` can be too high after a merge of two
        // bases that went apart; it is never 0 for new work.
        let ahead = words.step_by(2).filter_map(|n| n.parse().ok()).min()?;
        Some((name, ahead))
    });
    let by_ref: BTreeMap<&str, u32> = by_ref.collect();
    let ahead = signs.iter().filter_map(|(path, sign)| {
        let n = match &sign.0 {
            Some(branch) => by_ref.get(branch.as_str()).copied(),
            None => loose(path, &bases, until),
        };
        Some((path.clone(), n?))
    });
    Some(ahead.collect())
}

fn loose(path: &Path, bases: &[String], until: Instant) -> Option<u32> {
    let mut ask = vec!["rev-list", "--count", "HEAD", "--not"];
    ask.extend(bases.iter().map(String::as_str));
    read_by(path, &ask, Some(until))?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_count_serves_until_it_is_old_or_an_idle_folder_changed() {
        let now = Instant::now();
        let signs = |unpushed| {
            let sign = |n| (Some("b".to_string()), n, false, false);
            BTreeMap::from([("/w/a".into(), sign(0)), ("/w/b".into(), sign(unpushed))])
        };
        let kept = Kept {
            at: Some(now),
            signs: signs(0),
            ..Kept::default()
        };
        let in_b = [PathBuf::from("/w/b/src")];
        assert!(!Kept::default().serves(&signs(0), &[], now));
        assert!(kept.serves(&signs(0), &[], now + OLD - Duration::from_secs(1)));
        assert!(!kept.serves(&signs(0), &[], now + OLD));
        assert!(
            !kept.serves(&signs(1), &[], now),
            "a commit in an idle folder"
        );
        assert!(kept.serves(&signs(1), &in_b, now), "a session's own commit");
    }
}
